//! Work (作品) switching model: 作品1 fireworks, 作品2 weather, 作品3 Solstice.

/// Boot screen: single source of truth for `WorkManager` and `ui::apply_work`.
pub const DEFAULT_WORK: Work = Work::Solstice;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Work {
    Fireworks,
    Weather,
    Solstice,
}

impl Work {
    pub fn next(self) -> Self {
        match self {
            Work::Fireworks => Work::Weather,
            Work::Weather => Work::Solstice,
            Work::Solstice => Work::Fireworks,
        }
    }
}

pub struct WorkManager {
    current: Work,
}

impl WorkManager {
    pub const fn new() -> Self {
        Self {
            current: DEFAULT_WORK,
        }
    }

    pub fn current(&self) -> Work {
        self.current
    }

    pub fn toggle(&mut self) -> Work {
        self.current = self.current.next();
        self.current
    }
}
