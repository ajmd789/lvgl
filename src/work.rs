//! Work (作品) switching model: 作品1 fireworks, 作品2 weather, 作品3 Solstice.

/// Boot screen selected in `default-work.txt` and checked by build.rs.
pub const DEFAULT_WORK: Work = match env!("DEFAULT_WORK").as_bytes() {
    b"1" => Work::Fireworks,
    b"2" => Work::Weather,
    b"3" => Work::Solstice,
    _ => panic!("invalid Rust default work"),
};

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
