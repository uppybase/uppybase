use laravel::http::client;
use lettre::transport::smtp;

/// What a failure to send says about trying again.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Verdict {
    /// The provider was out of reach, busy or over its limit. It may say how long to wait.
    Temporary { wait_seconds: Option<i64> },
    /// The same email will be refused again.
    Final,
    /// The provider sends nothing to this address, usually after a bounce or a complaint.
    Suppressed,
    /// The provider cannot say whether the email left, so sending it again might deliver it twice.
    Unknown,
}

impl Verdict {
    pub const TEMPORARY: Verdict = Verdict::Temporary { wait_seconds: None };

    /// Reads it from an error a transport returned. Whatever is not recognised, such as a connection that broke, is
    /// worth another try.
    pub fn of(error: &laravel::Error) -> Self {
        error
            .chain()
            .find_map(|cause| {
                if let Some(refused) = cause.downcast_ref::<Refused>() {
                    return Some(refused.verdict);
                }
                if let Some(client::Error::Status(response)) = cause.downcast_ref::<client::Error>() {
                    return Some(Self::of_response(response));
                }

                cause
                    .downcast_ref::<smtp::Error>()
                    .filter(|error| error.is_permanent())
                    .map(|_| Verdict::Final)
            })
            .unwrap_or(Self::TEMPORARY)
    }

    pub fn of_response(response: &client::Response) -> Self {
        match response.status().as_u16() {
            408 | 409 | 425 | 429 | 500.. => Verdict::Temporary {
                wait_seconds: wait_seconds(response),
            },
            _ => Verdict::Final,
        }
    }
}

/// How long the provider asks to wait, when it says so in seconds.
pub fn wait_seconds(response: &client::Response) -> Option<i64> {
    response
        .header("retry-after")
        .and_then(|value| value.trim().parse().ok())
        .filter(|seconds| *seconds > 0)
}

/// An email its provider turned down. The HTTP response stays its source, which is how the queue tells a refusal from
/// an outage worth retrying.
#[derive(Debug, thiserror::Error)]
#[error("{message}")]
pub struct Refused {
    pub verdict: Verdict,
    pub message: String,
    #[source]
    pub response: Option<client::Error>,
}
