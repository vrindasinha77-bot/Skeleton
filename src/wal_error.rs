use std::fmt;

/// All errors that can be produced by the WAL and recovery paths.
///
/// Every fallible WAL function returns `Result<_, WalError>`.  No panics are
/// issued on malformed WAL data; every error path surfaces here instead.
#[derive(Debug)]
pub enum WalError {
    /// An underlying I/O error.  Wraps `std::io::Error` so the `?` operator
    /// can be used throughout WAL and recovery code.
    IoError(std::io::Error),

    /// A WAL entry whose payload-length field exceeds the remaining bytes in
    /// the file, found at a non-terminal position.  `sequence` identifies the
    /// offending entry.
    CorruptEntry { sequence: u64 },

    /// A checkpoint operation failed partway through.  `wal.log` is left
    /// unchanged when this variant is returned.
    CheckpointFailed,

    /// The startup recovery procedure encountered an unrecoverable error.
    RecoveryFailed,
}

// ── Display ──────────────────────────────────────────────────────────────────

impl fmt::Display for WalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WalError::IoError(e) => write!(f, "WAL I/O error: {}", e),
            WalError::CorruptEntry { sequence } => {
                write!(f, "WAL corrupt entry at sequence {}", sequence)
            }
            WalError::CheckpointFailed => write!(f, "WAL checkpoint failed"),
            WalError::RecoveryFailed => write!(f, "WAL recovery failed"),
        }
    }
}

// ── std::error::Error ────────────────────────────────────────────────────────

impl std::error::Error for WalError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            WalError::IoError(e) => Some(e),
            _ => None,
        }
    }
}

// ── From<std::io::Error> ─────────────────────────────────────────────────────

/// Allows the `?` operator to convert any `std::io::Error` into `WalError`
/// automatically anywhere the return type is `Result<_, WalError>`.
impl From<std::io::Error> for WalError {
    fn from(e: std::io::Error) -> Self {
        WalError::IoError(e)
    }
}

// ── Tests ────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;

    #[test]
    fn wal_error_variants_construct_and_match() {
        // IoError wraps std::io::Error
        let io_err = WalError::IoError(io::Error::new(io::ErrorKind::Other, "disk full"));
        assert!(matches!(io_err, WalError::IoError(_)));

        // CorruptEntry carries the sequence number
        let corrupt = WalError::CorruptEntry { sequence: 42 };
        assert!(matches!(corrupt, WalError::CorruptEntry { sequence: 42 }));

        // CheckpointFailed
        let chk = WalError::CheckpointFailed;
        assert!(matches!(chk, WalError::CheckpointFailed));

        // RecoveryFailed
        let rec = WalError::RecoveryFailed;
        assert!(matches!(rec, WalError::RecoveryFailed));
    }

    #[test]
    fn from_io_error_wraps_into_wal_error() {
        let io_err = io::Error::new(io::ErrorKind::NotFound, "file missing");
        let wal_err: WalError = io_err.into();
        assert!(matches!(wal_err, WalError::IoError(_)));
    }

    #[test]
    fn display_messages_are_non_empty() {
        let variants: Vec<WalError> = vec![
            WalError::IoError(io::Error::new(io::ErrorKind::Other, "x")),
            WalError::CorruptEntry { sequence: 7 },
            WalError::CheckpointFailed,
            WalError::RecoveryFailed,
        ];
        for v in variants {
            assert!(!v.to_string().is_empty(), "Display must produce a message");
        }
    }

    #[test]
    fn source_is_set_for_io_error_only() {
        use std::error::Error;

        let io_variant = WalError::IoError(io::Error::new(io::ErrorKind::Other, "x"));
        assert!(io_variant.source().is_some());

        let other = WalError::CheckpointFailed;
        assert!(other.source().is_none());
    }
}
