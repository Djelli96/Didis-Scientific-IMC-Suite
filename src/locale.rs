//! Language for UI text, diagnostics and the reports generated on this thread.

use std::cell::Cell;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Language {
    #[default]
    German,
    English,
}

thread_local! {
    static CURRENT: Cell<Language> = const { Cell::new(Language::German) };
}

impl Language {
    pub fn from_env() -> Self {
        match std::env::var("SUITE_LANGUAGE").as_deref() {
            Ok("en") => Self::English,
            _ => Self::German,
        }
    }

    pub fn current() -> Self {
        CURRENT.get()
    }

    pub fn set(self) {
        CURRENT.set(self);
    }
}
