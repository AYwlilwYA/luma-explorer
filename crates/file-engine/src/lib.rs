mod index;
mod record;

#[cfg(windows)]
pub mod archive;
#[cfg(windows)]
mod browse;
#[cfg(windows)]
mod drag;
#[cfg(windows)]
pub mod interop;
#[cfg(windows)]
mod ntfs;
#[cfg(windows)]
pub mod open;
#[cfg(windows)]
mod ole_files;
#[cfg(windows)]
pub mod operations;
#[cfg(windows)]
mod index_budget;
#[cfg(windows)]
pub use index_budget::VOLUME_INDEX_LIMIT;
#[cfg(windows)]
pub mod preview;
#[cfg(windows)]
mod request;
#[cfg(windows)]
pub mod shell;
#[cfg(windows)]
mod watch;
#[cfg(windows)]
mod worker;

#[cfg(windows)]
pub use browse::folder_sizes::FolderSizes;
#[cfg(windows)]
pub use browse::{
    Browser, DirectoryCursor, DirectoryEntry, DirectoryPage, DirectorySort, KnownFolder,
    ListOptions, LocationRef, Locator, Place, PlaceholderMetadata,
};
pub use index::{Entry, ItemRef, Match, Query, SearchCursor, SearchFilter, SearchPage};
#[cfg(windows)]
pub use request::Request;
#[cfg(windows)]
pub use watch::{DirectoryChange, WatchEvent, WatchSubscription, watch_tree};
#[cfg(windows)]
pub use worker::{Engine, IndexState, IndexStatus, SearchOutput, SearchTask, search_volumes};

use std::io;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("The request contains invalid input")]
    InvalidInput,
    #[error("The requested destination already exists")]
    Conflict,
    #[error("The outcome requires inspection before retrying")]
    OutcomeUnknown,
    #[error("The archive could not be published and its staging remains at {staging:?}")]
    ArchiveStaging {
        staging: std::path::PathBuf,
        #[source]
        cause: Box<Error>,
    },
    #[error("The directory move requires inspection of its staging paths")]
    MoveInterrupted {
        source_backup: Option<std::path::PathBuf>,
        destination_staging: std::path::PathBuf,
    },
    #[error("The Windows Recycle Bin cannot accept this item")]
    RecycleUnavailable,
    #[error("The storage provider does not support this action")]
    Unsupported,
    #[error("The preview renderer could not be loaded")]
    PreviewUnavailable,
    #[error("The preview exceeds the configured size limit")]
    PreviewTooLarge,
    #[error("Access is denied under the current user token")]
    AccessDenied,
    #[error("The selected volume is offline")]
    Offline,
    #[error("The volume has no active USN journal")]
    JournalUnavailable,
    #[error("The journal no longer covers the index checkpoint")]
    JournalGap,
    #[error("The NTFS record buffer is invalid or unsupported")]
    InvalidRecord,
    #[error("The index is not ready")]
    IndexUnavailable,
    #[error("The requested snapshot has expired")]
    SnapshotExpired,
    #[error("The requested location no longer points to the same folder")]
    StaleReference,
    #[error("The requested location was not found")]
    NotFound,
    #[error("No application is associated with this file type")]
    NoFileAssociation,
    #[error("The requested location is not a directory")]
    NotDirectory,
    #[error("The request was cancelled")]
    Cancelled,
    #[error("The engine is at capacity")]
    Busy,
    #[error("The engine has shut down")]
    Closed,
    #[error("The database file belongs to a different application or schema")]
    UnexpectedDatabase,
    #[error("Windows error 0x{0:08X}")]
    Windows(u32),
    #[error(transparent)]
    Database(#[from] rusqlite::Error),
    #[error(transparent)]
    Io(#[from] io::Error),
}

#[cfg(test)]
use {index::Index, record::decode_v2};

#[cfg(test)]
mod tests;

#[cfg(all(test, windows))]
mod browse_tests;
