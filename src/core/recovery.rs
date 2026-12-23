//! Сторож: когда перезапускать обход, а когда остановиться. Только решение — сам перезапуск делает программа.
use super::dt::Dt;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum WatchStep {
    None,
    Restart,
    GiveUp,
}

/// Не больше трёх перезапусков за пять минут.
pub const MAX_TRIES: usize = 3;
pub const WINDOW_SEC: f64 = 300.0;
/// После неудачного запуска подождать, а не пробовать сразу.
pub const PAUSE_SEC: f64 = 10.0;

pub struct RestartGuard {
    /// Обход должен работать: если его нет — это сбой.
    pub expected: bool,
    tries: Vec<Dt>,
    failed_at: Dt,
}

impl Default for RestartGuard {
    fn default() -> Self {
        Self { expected: false, tries: Vec::new(), failed_at: Dt::MIN }
    }
}

impl RestartGuard {
    pub fn count(&self) -> usize {
        self.tries.len()
    }

    /// Обход не работает — что делать сейчас.
    pub fn next(&mut self, now: Dt) -> WatchStep {
        if !self.expected || now.since(self.failed_at) < PAUSE_SEC {
            return WatchStep::None;
        }
        self.tries.retain(|t| now.since(*t) <= WINDOW_SEC);
        if self.tries.len() >= MAX_TRIES {
            self.expected = false;
            return WatchStep::GiveUp;
        }
        self.tries.push(now);
        WatchStep::Restart
    }

    /// Перезапуск не удался: обход всё ещё должен работать, поэтому попытки продолжаются.
    pub fn restart_failed(&mut self, now: Dt) {
        self.expected = true;
        self.failed_at = now;
    }
}
