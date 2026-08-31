use std::fmt;

/// Errors produced by Axon. Stage 1 only produces parse errors; evaluation
/// errors will extend this enum in later stages, so it is `#[non_exhaustive]`:
/// downstream matches must include a wildcard arm.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum AxonError {
    /// The expression could not be parsed. Carries a human-readable message and
    /// the remaining (unconsumed) input at the point of failure.
    Parse { message: String, remaining: String },
}

impl fmt::Display for AxonError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AxonError::Parse { message, remaining } => {
                if remaining.is_empty() {
                    write!(f, "parse error: {message}")
                } else {
                    write!(f, "parse error: {message} (at {remaining:?})")
                }
            }
        }
    }
}

impl std::error::Error for AxonError {}
