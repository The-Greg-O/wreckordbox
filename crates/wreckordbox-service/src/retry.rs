//! Asking once more when the Library service went away under a client.
//!
//! The window hosts the service, so a window that restarts takes the
//! service with it for a moment: a command sent just then finds the
//! connection closed or nobody on the socket. A client whose command
//! changes nothing may wait a little and ask again, once, before it tells
//! the caller; a command that changes something is never repeated here,
//! because the service may have done it before it went.

use std::time::Duration;

use crate::protocol::{codes, ServiceError};

/// How long to wait before asking again, in milliseconds, when the
/// environment does not say (`WRECKORDBOX_RETRY_WAIT_MS`; 0 asks at once).
pub const DEFAULT_WAIT_MS: u64 = 1_500;

/// The variable that overrides [`DEFAULT_WAIT_MS`].
pub const WAIT_VARIABLE: &str = "WRECKORDBOX_RETRY_WAIT_MS";

/// What a client's error starts with when the connection went.
const LOST: &str = "lost the Library service";

/// The wait before the second try.
#[must_use]
pub fn wait() -> Duration {
    let millis = std::env::var(WAIT_VARIABLE)
        .ok()
        .and_then(|text| text.trim().parse::<u64>().ok())
        .unwrap_or(DEFAULT_WAIT_MS);
    Duration::from_millis(millis)
}

/// Whether `error` says the service went away (the connection closed, or
/// nobody answers on the socket), not that it refused the command.
#[must_use]
pub fn lost(error: &ServiceError) -> bool {
    error.code == codes::SERVICE_NOT_RUNNING
        || (error.code == codes::SERVICE_FAILED && error.message.starts_with(LOST))
}

/// Makes `attempt`; when the service went away under it, waits
/// ([`wait`]) and makes it once more. A second loss is answered with both
/// said, so the caller knows it was asked twice. Only for an attempt that
/// changes nothing.
///
/// # Errors
/// The attempt's own error, when it is not a lost service, or the second
/// attempt's.
pub fn once<T>(mut attempt: impl FnMut() -> Result<T, ServiceError>) -> Result<T, ServiceError> {
    match attempt() {
        Err(first) if lost(&first) => {
            let waited = wait();
            std::thread::sleep(waited);
            attempt().map_err(|mut second| {
                if lost(&second) {
                    second.message = format!(
                        "{} (asked again after {} ms and it was still gone: the window may be \
                         restarting; try again in a moment)",
                        second.message,
                        waited.as_millis()
                    );
                }
                second
            })
        }
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gone() -> ServiceError {
        ServiceError::new(
            codes::SERVICE_FAILED,
            format!("{LOST}: it closed the connection"),
        )
    }

    #[test]
    fn a_lost_service_is_asked_once_more_and_a_refusal_is_not() {
        std::env::set_var(WAIT_VARIABLE, "0");
        let mut tries = 0;
        let answer = once(|| {
            tries += 1;
            if tries == 1 {
                Err(gone())
            } else {
                Ok(tries)
            }
        });
        assert_eq!(answer.ok(), Some(2));

        let mut tries = 0;
        let refused: Result<(), _> = once(|| {
            tries += 1;
            Err(ServiceError::new(codes::TRACK_NOT_FOUND, "no such track"))
        });
        assert_eq!(tries, 1);
        assert_eq!(
            refused.map_err(|e| e.code),
            Err(codes::TRACK_NOT_FOUND.to_owned())
        );

        let mut tries = 0;
        let twice: Result<(), _> = once(|| {
            tries += 1;
            Err(gone())
        });
        assert_eq!(tries, 2);
        let message = twice.err().map(|e| e.message).unwrap_or_default();
        assert!(message.contains("asked again after 0 ms"), "{message}");
    }
}
