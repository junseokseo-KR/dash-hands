//! Reaches the phone's own wireless debugging, so that the app needs no helper app and no computer.
//! The protocol is described in AOSP under packages/modules/adb.

mod key;
mod pair;
mod wire;

pub use key::Key;
pub use pair::pair;
pub use wire::{Adb, find, open};

pub type Error = Box<dyn std::error::Error + Send + Sync>;
pub type Result<T> = std::result::Result<T, Error>;
