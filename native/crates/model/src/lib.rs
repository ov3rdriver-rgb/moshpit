//! The project model (L0): `.mosh` files of every version, the migration chain, and the typed parts the engine
//! reads. A port of packages/project/src/format.ts and the engine's model types.

pub mod format;
pub mod ids;
pub mod jsnum;
pub mod types;

pub use format::{FormatError, KeepAll, PROJECT_VERSION, Resolver, from_file, from_value, migrate, to_file};
pub use types::*;
