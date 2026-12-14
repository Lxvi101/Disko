//! Disko's apps crate: installed apps with everything that belongs to them (and uninstalling
//! them to the Trash), and coding-agent sessions per tool → project → session.
//!
//! Public API:
//! - [`apps()`] → `Vec<AppInfo>` (largest first)
//! - [`uninstall()`] → [`Uninstall`] (a `CleanResult` plus admin-deleted paths and notes)
//! - [`sessions()`] → `Vec<AgentTool>` (largest first)
//! - [`storage()`] → `Option<AppStorage>`: one app's full storage inventory (every simulator,
//!   runtime, cache …) as findings the user picks from; [`storage::recheck`] before removing
//! - [`cloud::places()`] → `Vec<CloudPlace>`: iCloud Drive, Google Drive & co., Photos, with what's local
//! - [`launchers::games()`] → `Vec<Game>`: Steam games and CrossOver bottles
//! - [`size::invalidate`] after removals made elsewhere (sizes are cached for 5 minutes)

pub mod apps;
pub mod cloud;
pub mod launchers;
pub mod sessions;
pub mod size;
pub mod storage;
pub mod types;
pub mod uninstall;
pub(crate) mod util;

pub use apps::apps;
pub use sessions::sessions;
pub use storage::{storage, AppStorage, StorageGroup};
pub use types::*;
pub use uninstall::uninstall;
