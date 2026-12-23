package tasks

import (
	"context"
	"fmt"
	"slices"
	"strings"
	"sync"
	"sync/atomic"
	"time"
)

const (
	maxTasks    = 30
	maxLogLines = 500
)

// Status describes the lifecycle state of a background mise operation.
type Status string

const (
	StatusRunning Status = "running"
	StatusSuccess Status = "success"
	StatusError   Status = "error"
)

// Task captures metadata and live log output for a single mise action.
type Task struct {
	ID         string    `json:"id"`
	Title      string    `json:"title"`
	Command    string    `json:"command"`
	Dir        string    `json:"dir,omitempty"`
	Status     Status    `json:"status"`
	Error      string    `json:"error,omitempty"`
	Logs       []string  `json:"logs"`
	StartedAt  time.Time `json:"started_at"`
	FinishedAt time.Time `json:"finished_at,omitempty"`
}

// RunnerFn executes the work and streams output lines via emit.
type RunnerFn func(ctx context.Context, emit func(line string)) error

// Manager schedules background mise tasks and stores their live logs.
type Manager struct {
	mu    sync.RWMutex
	seq   atomic.Uint64
	tasks []*Task
}

// NewManager creates an empty task manager.
func NewManager() *Manager {
	return &Manager{
		tasks: make([]*Task, 0, maxTasks),
	}
}

// Start launches an asynchronous task and immediately returns its initial snapshot.
func (m *Manager) Start(title, command, dir string, fn RunnerFn) Task {
	id := fmt.Sprintf("task-%d-%d", time.Now().UnixMilli(), m.seq.Add(1))
	t := &Task{
		ID:        id,
		Title:     title,
		Command:   command,
		Dir:       dir,
		Status:    StatusRunning,
		Logs:      []string{fmt.Sprintf("$ %s", command)},
		StartedAt: time.Now(),
	}

	m.mu.Lock()
	m.tasks = append([]*Task{t}, m.tasks...)
	if len(m.tasks) > maxTasks {
		m.tasks = m.tasks[:maxTasks]
	}
	snapshot := cloneTask(t)
	m.mu.Unlock()

	go func() {
		ctx, cancel := context.WithTimeout(context.Background(), 20*time.Minute)
		defer cancel()

		err := fn(ctx, func(line string) {
			trimmed := strings.TrimSpace(line)
			if trimmed == "" {
				return
			}
			m.mu.Lock()
			if len(t.Logs) >= maxLogLines {
				t.Logs = append(t.Logs[1:], trimmed)
			} else {
				t.Logs = append(t.Logs, trimmed)
			}
			m.mu.Unlock()
		})

		m.mu.Lock()
		t.FinishedAt = time.Now()
		if err != nil {
			t.Status = StatusError
			t.Error = err.Error()
			t.Logs = append(t.Logs, fmt.Sprintf("[错误] %s", err.Error()))
		} else {
			t.Status = StatusSuccess
			t.Logs = append(t.Logs, "[完成] 操作执行成功")
		}
		m.mu.Unlock()
	}()

	return snapshot
}

// List returns snapshots of all tracked tasks, newest first.
func (m *Manager) List() []Task {
	m.mu.RLock()
	defer m.mu.RUnlock()
	out := make([]Task, 0, len(m.tasks))
	for _, t := range m.tasks {
		out = append(out, cloneTask(t))
	}
	return out
}

// Get returns a single task by ID.
func (m *Manager) Get(id string) (Task, bool) {
	m.mu.RLock()
	defer m.mu.RUnlock()
	for _, t := range m.tasks {
		if t.ID == id {
			return cloneTask(t), true
		}
	}
	return Task{}, false
}

// ClearFinished removes completed tasks while keeping any currently running tasks.
func (m *Manager) ClearFinished() []Task {
	m.mu.Lock()
	defer m.mu.Unlock()
	kept := make([]*Task, 0, len(m.tasks))
	for _, t := range m.tasks {
		if t.Status == StatusRunning {
			kept = append(kept, t)
		}
	}
	m.tasks = kept
	out := make([]Task, 0, len(m.tasks))
	for _, t := range m.tasks {
		out = append(out, cloneTask(t))
	}
	return out
}

func cloneTask(t *Task) Task {
	return Task{
		ID:         t.ID,
		Title:      t.Title,
		Command:    t.Command,
		Dir:        t.Dir,
		Status:     t.Status,
		Error:      t.Error,
		Logs:       slices.Clone(t.Logs),
		StartedAt:  t.StartedAt,
		FinishedAt: t.FinishedAt,
	}
}
