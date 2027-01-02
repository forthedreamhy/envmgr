use std::collections::HashMap;
use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use tokio::sync::{Mutex as AsyncMutex, watch};

use crate::util::EmitFn;

const MAX_TASKS: usize = 30;
const MAX_LOG_LINES: usize = 500;
const TASK_TIMEOUT: Duration = Duration::from_secs(20 * 60);

/// Engine scope for serializing concurrent mutating operations and targeted UI refresh.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TaskEngine {
    Mise,
    Uv,
    #[default]
    General,
}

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
    #[serde(default)]
    pub engine: TaskEngine,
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

/// Schedules background tasks, serializes same-engine mutations, supports cancellation, and tracks revisions.
pub struct Manager {
    seq: AtomicU64,
    revision: Arc<AtomicU64>,
    tasks: Arc<RwLock<Vec<Arc<RwLock<Task>>>>>,
    cancellers: Arc<RwLock<HashMap<String, watch::Sender<bool>>>>,
    mise_lock: Arc<AsyncMutex<()>>,
    uv_lock: Arc<AsyncMutex<()>>,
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
            revision: Arc::new(AtomicU64::new(1)),
            tasks: Arc::new(RwLock::new(Vec::with_capacity(MAX_TASKS))),
            cancellers: Arc::new(RwLock::new(HashMap::new())),
            mise_lock: Arc::new(AsyncMutex::new(())),
            uv_lock: Arc::new(AsyncMutex::new(())),
        }
    }

    /// Returns the monotonic state revision used for lightweight incremental polling.
    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }

    fn bump_revision(&self) {
        self.revision.fetch_add(1, Ordering::Release);
    }

    /// Launches a general asynchronous task without engine serialization.
    pub fn start<F, Fut>(&self, title: String, command: String, dir: String, runner: F) -> Task
    where
        F: FnOnce(EmitFn) -> Fut + Send + 'static,
        Fut: Future<Output = Result<(), String>> + Send + 'static,
    {
        self.start_with_engine(TaskEngine::General, title, command, dir, runner)
    }

    /// Launches an asynchronous task scoped to `engine`.
    /// Tasks targeting the same engine (`Mise` or `Uv`) execute serially to avoid lock/download conflicts.
    pub fn start_with_engine<F, Fut>(
        &self,
        engine: TaskEngine,
        title: String,
        command: String,
        dir: String,
        runner: F,
    ) -> Task
    where
        F: FnOnce(EmitFn) -> Fut + Send + 'static,
        Fut: Future<Output = Result<(), String>> + Send + 'static,
    {
        let seq = self.seq.fetch_add(1, Ordering::Relaxed) + 1;
        let now = Utc::now();
        let id = format!("task-{}-{seq}", now.timestamp_millis());
        let task = Arc::new(RwLock::new(Task {
            id: id.clone(),
            title,
            command: command.clone(),
            engine,
            dir,
            status: Status::Running,
            error: String::new(),
            logs: vec![format!("$ {command}")],
            started_at: now,
            finished_at: None,
        }));

        let (cancel_tx, mut cancel_rx) = watch::channel(false);
        {
            let mut map = self.cancellers.write().expect("cancellers write lock");
            map.insert(id.clone(), cancel_tx);
        }

        let snapshot = {
            let mut list = self.tasks.write().expect("tasks write lock");
            list.insert(0, Arc::clone(&task));
            if list.len() > MAX_TASKS {
                list.truncate(MAX_TASKS);
            }
            task.read().expect("task read lock").clone()
        };
        self.bump_revision();

        let revision = Arc::clone(&self.revision);
        let task_for_emit = Arc::clone(&task);
        let rev_for_emit = Arc::clone(&revision);
        let emit: EmitFn = Arc::new(move |line: String| {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                return;
            }
            {
                let mut guard = task_for_emit.write().expect("task write lock");
                if guard.logs.len() >= MAX_LOG_LINES {
                    guard.logs.remove(0);
                }
                guard.logs.push(trimmed.to_string());
            }
            rev_for_emit.fetch_add(1, Ordering::Release);
        });

        let engine_lock = match engine {
            TaskEngine::Mise => Some(Arc::clone(&self.mise_lock)),
            TaskEngine::Uv => Some(Arc::clone(&self.uv_lock)),
            TaskEngine::General => None,
        };
        let cancellers = Arc::clone(&self.cancellers);
        let task_id = id;

        tokio::spawn(async move {
            let mut cancelled = false;
            let _engine_guard = if let Some(ref lock) = engine_lock {
                if let Ok(guard) = lock.try_lock() {
                    Some(guard)
                } else {
                    emit("[排队] 等待同引擎前序任务完成...".to_string());
                    tokio::select! {
                        biased;
                        _ = wait_cancelled(&mut cancel_rx) => {
                            cancelled = true;
                            None
                        }
                        guard = lock.lock() => Some(guard),
                    }
                }
            } else {
                None
            };

            let result = if cancelled || *cancel_rx.borrow() {
                cancelled = true;
                Err("任务已被取消".to_string())
            } else {
                let run_fut = runner(emit);
                tokio::select! {
                    biased;
                    _ = wait_cancelled(&mut cancel_rx) => {
                        cancelled = true;
                        Err("任务已被取消".to_string())
                    }
                    timed = tokio::time::timeout(TASK_TIMEOUT, run_fut) => {
                        match timed {
                            Ok(res) => res,
                            Err(_) => Err("任务执行超时（超过 20 分钟）".to_string()),
                        }
                    }
                }
            };

            {
                let mut map = cancellers.write().expect("cancellers write lock");
                map.remove(&task_id);
            }

            {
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
                        if cancelled {
                            guard.logs.push("[已取消] 任务已被用户中止".to_string());
                        } else {
                            guard.logs.push(format!("[错误] {err}"));
                        }
                    }
                }
            }
            revision.fetch_add(1, Ordering::Release);
        });

        snapshot
    }

    /// Requests cancellation of a running or queued task by ID.
    pub fn cancel(&self, id: &str) -> Result<Task, String> {
        let trimmed = id.trim();
        if trimmed.is_empty() {
            return Err("任务 ID 不能为空".to_string());
        }
        let sender = {
            let map = self.cancellers.read().expect("cancellers read lock");
            map.get(trimmed).cloned()
        };
        let Some(tx) = sender else {
            return Err("任务不存在或已结束".to_string());
        };
        let _ = tx.send(true);
        self.bump_revision();
        self.get(trimmed)
            .ok_or_else(|| "任务不存在或已结束".to_string())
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
        let out: Vec<Task> = list
            .iter()
            .map(|t| t.read().expect("task read lock").clone())
            .collect();
        drop(list);
        self.bump_revision();
        out
    }
}

async fn wait_cancelled(rx: &mut watch::Receiver<bool>) {
    if *rx.borrow() {
        return;
    }
    while rx.changed().await.is_ok() {
        if *rx.borrow() {
            return;
        }
    }
    std::future::pending::<()>().await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[tokio::test]
    async fn test_manager_lifecycle() {
        let m = Manager::new();
        let rev0 = m.revision();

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
                assert!(m.revision() > rev0);
                let cleared = m.clear_finished();
                assert!(cleared.is_empty());
                return;
            }
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
        panic!("tasks did not complete within deadline");
    }

    #[tokio::test]
    async fn test_same_engine_tasks_serialize() {
        let m = Manager::new();
        let order: Arc<Mutex<Vec<&'static str>>> = Arc::new(Mutex::new(Vec::new()));

        let o1 = Arc::clone(&order);
        let t1 = m.start_with_engine(
            TaskEngine::Mise,
            "first".to_string(),
            "mise install a".to_string(),
            String::new(),
            move |_| async move {
                o1.lock().unwrap().push("start-1");
                tokio::time::sleep(Duration::from_millis(80)).await;
                o1.lock().unwrap().push("end-1");
                Ok(())
            },
        );

        // Give t1 a brief moment to acquire mise_lock first.
        tokio::time::sleep(Duration::from_millis(15)).await;

        let o2 = Arc::clone(&order);
        let t2 = m.start_with_engine(
            TaskEngine::Mise,
            "second".to_string(),
            "mise clean".to_string(),
            String::new(),
            move |_| async move {
                o2.lock().unwrap().push("start-2");
                o2.lock().unwrap().push("end-2");
                Ok(())
            },
        );

        let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
        while tokio::time::Instant::now() < deadline {
            let a = m.get(&t1.id).unwrap();
            let b = m.get(&t2.id).unwrap();
            if a.status != Status::Running && b.status != Status::Running {
                assert_eq!(
                    *order.lock().unwrap(),
                    vec!["start-1", "end-1", "start-2", "end-2"]
                );
                assert!(b.logs.iter().any(|l| l.contains("排队")));
                return;
            }
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
        panic!("serialized tasks did not finish in time");
    }

    #[tokio::test]
    async fn test_cancel_running_task() {
        let m = Manager::new();
        let tk = m.start_with_engine(
            TaskEngine::Uv,
            "long task".to_string(),
            "uv python install 3.13".to_string(),
            String::new(),
            |_emit| async move {
                tokio::time::sleep(Duration::from_secs(30)).await;
                Ok(())
            },
        );

        tokio::time::sleep(Duration::from_millis(20)).await;
        m.cancel(&tk.id).expect("cancel should succeed");

        let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
        while tokio::time::Instant::now() < deadline {
            let cur = m.get(&tk.id).unwrap();
            if cur.status != Status::Running {
                assert_eq!(cur.status, Status::Error);
                assert!(cur.error.contains("取消"));
                assert!(cur.logs.iter().any(|l| l.contains("已取消")));
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("cancelled task did not terminate promptly");
    }
}
