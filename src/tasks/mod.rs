use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::util::EmitFn;

const MAX_TASKS: usize = 30;
const MAX_LOG_LINES: usize = 500;
const TASK_TIMEOUT: Duration = Duration::from_secs(20 * 60);

/// Lifecycle state of a background operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Running,
    Success,
    Error,
}

/// Metadata and live log output for a single background action.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Task {
    pub id: String,
    pub title: String,
    pub command: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub dir: String,
    pub status: Status,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub error: String,
    #[serde(default)]
    pub logs: Vec<String>,
    pub started_at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<DateTime<Utc>>,
}

/// Schedules background tasks and stores their live logs.
pub struct Manager {
    seq: AtomicU64,
    tasks: Arc<RwLock<Vec<Arc<RwLock<Task>>>>>,
}

impl Default for Manager {
    fn default() -> Self {
        Self::new()
    }
}

impl Manager {
    pub fn new() -> Self {
        Self {
            seq: AtomicU64::new(0),
            tasks: Arc::new(RwLock::new(Vec::with_capacity(MAX_TASKS))),
        }
    }

    /// Launches an asynchronous task and immediately returns its initial snapshot.
    pub fn start<F, Fut>(&self, title: String, command: String, dir: String, runner: F) -> Task
    where
        F: FnOnce(EmitFn) -> Fut + Send + 'static,
        Fut: Future<Output = Result<(), String>> + Send + 'static,
    {
        let seq = self.seq.fetch_add(1, Ordering::Relaxed) + 1;
        let now = Utc::now();
        let id = format!("task-{}-{seq}", now.timestamp_millis());
        let task = Arc::new(RwLock::new(Task {
            id,
            title,
            command: command.clone(),
            dir,
            status: Status::Running,
            error: String::new(),
            logs: vec![format!("$ {command}")],
            started_at: now,
            finished_at: None,
        }));

        let snapshot = {
            let mut list = self.tasks.write().expect("tasks write lock");
            list.insert(0, Arc::clone(&task));
            if list.len() > MAX_TASKS {
                list.truncate(MAX_TASKS);
            }
            task.read().expect("task read lock").clone()
        };

        let task_for_emit = Arc::clone(&task);
        let emit: EmitFn = Arc::new(move |line: String| {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                return;
            }
            let mut guard = task_for_emit.write().expect("task write lock");
            if guard.logs.len() >= MAX_LOG_LINES {
                guard.logs.remove(0);
            }
            guard.logs.push(trimmed.to_string());
        });

        tokio::spawn(async move {
            let result = match tokio::time::timeout(TASK_TIMEOUT, runner(emit)).await {
                Ok(res) => res,
                Err(_) => Err("任务执行超时（超过 20 分钟）".to_string()),
            };

            let mut guard = task.write().expect("task write lock");
            guard.finished_at = Some(Utc::now());
            match result {
                Ok(()) => {
                    guard.status = Status::Success;
                    guard.logs.push("[完成] 操作执行成功".to_string());
                }
                Err(err) => {
                    guard.status = Status::Error;
                    guard.error = err.clone();
                    guard.logs.push(format!("[错误] {err}"));
                }
            }
        });

        snapshot
    }

    /// Returns snapshots of all tracked tasks, newest first.
    pub fn list(&self) -> Vec<Task> {
        let list = self.tasks.read().expect("tasks read lock");
        list.iter()
            .map(|t| t.read().expect("task read lock").clone())
            .collect()
    }

    /// Returns a single task by ID.
    pub fn get(&self, id: &str) -> Option<Task> {
        let list = self.tasks.read().expect("tasks read lock");
        for t in list.iter() {
            let guard = t.read().expect("task read lock");
            if guard.id == id {
                return Some(guard.clone());
            }
        }
        None
    }

    /// Removes completed tasks while keeping any currently running tasks.
    pub fn clear_finished(&self) -> Vec<Task> {
        let mut list = self.tasks.write().expect("tasks write lock");
        list.retain(|t| t.read().expect("task read lock").status == Status::Running);
        list.iter()
            .map(|t| t.read().expect("task read lock").clone())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_manager_lifecycle() {
        let m = Manager::new();

        let ok_task = m.start(
            "安装 node@22".to_string(),
            "mise install node@22".to_string(),
            String::new(),
            |emit| async move {
                emit("downloading node@22".to_string());
                Ok(())
            },
        );

        let fail_task = m.start(
            "失败任务".to_string(),
            "mise install bad@0".to_string(),
            String::new(),
            |emit| async move {
                emit("resolving...".to_string());
                Err("not found".to_string())
            },
        );

        let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
        while tokio::time::Instant::now() < deadline {
            let a = m.get(&ok_task.id).unwrap();
            let b = m.get(&fail_task.id).unwrap();
            if a.status != Status::Running && b.status != Status::Running {
                assert_eq!(a.status, Status::Success);
                assert_eq!(b.status, Status::Error);
                assert!(!b.error.is_empty());
                let cleared = m.clear_finished();
                assert!(cleared.is_empty());
                return;
            }
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
        panic!("tasks did not complete within deadline");
    }
}
