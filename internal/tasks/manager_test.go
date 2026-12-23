package tasks

import (
	"context"
	"errors"
	"testing"
	"time"
)

func TestManagerLifecycle(t *testing.T) {
	m := NewManager()

	okTask := m.Start("安装 node@22", "mise install node@22", "", func(ctx context.Context, emit func(string)) error {
		emit("downloading node@22")
		return nil
	})
	failTask := m.Start("失败任务", "mise install bad@0", "", func(ctx context.Context, emit func(string)) error {
		emit("resolving...")
		return errors.New("not found")
	})

	deadline := time.Now().Add(3 * time.Second)
	for time.Now().Before(deadline) {
		a, _ := m.Get(okTask.ID)
		b, _ := m.Get(failTask.ID)
		if a.Status != StatusRunning && b.Status != StatusRunning {
			if a.Status != StatusSuccess {
				t.Fatalf("expected success, got %s", a.Status)
			}
			if b.Status != StatusError || b.Error == "" {
				t.Fatalf("expected error task, got %+v", b)
			}
			cleared := m.ClearFinished()
			if len(cleared) != 0 {
				t.Fatalf("expected cleared task list, got %d", len(cleared))
			}
			return
		}
		time.Sleep(15 * time.Millisecond)
	}
	t.Fatal("tasks did not complete within deadline")
}
