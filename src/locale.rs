//! Language for UI text, diagnostics and the reports generated on this thread.

use std::cell::Cell;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Language {
    #[default]
    German,
    English,
}

thread_local! {
    static CURRENT: Cell<Language> = const { Cell::new(Language::German) };
}

impl Language {
    pub(crate) fn from_env() -> Self {
        match std::env::var("SUITE_LANGUAGE").as_deref() {
            Ok("en") => Self::English,
            _ => Self::German,
        }
    }

    pub(crate) fn current() -> Self {
        CURRENT.get()
    }

    pub(crate) fn set(self) {
        CURRENT.set(self);
    }
}
