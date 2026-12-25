use laravel::http::{Next, middleware};
use laravel::prelude::*;
use laravel::stream::StreamExt;
use laravel::task;

/// How much of a body is read. `curl` fails when its log is not taken in whole, so only one that is absurdly long is
/// broken off. No more than the end is ever held in memory.
const READ_BYTES: usize = 20 * 1024 * 1024;
/// How much is kept: the end, which is where a script says what went wrong.
const KEPT_BYTES: usize = 10 * 1024;

/// The end of what a job printed, as it came along with its heartbeat.
#[derive(Clone)]
pub struct JobOutput(pub String);

/// Takes the body off a heartbeat before anything else looks at it. `curl --data-binary` calls a log a form, and a
/// log that is no valid form or longer than a form may be must not cost the heartbeat it came with.
#[middleware]
pub async fn read_job_output(request: Request, next: Next) -> laravel::Result<Response> {
    if !request.path().starts_with("/api/push/") {
        return Ok(next.run(request).await);
    }

    let mut request = request.into_http();
    let mut chunks = std::mem::take(request.body_mut()).into_data_stream();
    let mut kept: Vec<u8> = Vec::new();
    let mut read = 0;

    // A body that stalls or breaks off leaves what came in before that.
    let _ = task::timeout(10.seconds(), async {
        while let Some(Ok(chunk)) = chunks.next().await {
            read += chunk.len();
            kept.extend_from_slice(&chunk);
            kept.drain(..kept.len().saturating_sub(KEPT_BYTES));

            if read >= READ_BYTES {
                break;
            }
        }
    })
    .await;

    for header in [
        "content-type",
        "content-length",
        "content-encoding",
        "transfer-encoding",
    ] {
        request.headers_mut().remove(header);
    }

    if let Some(output) = readable(&kept) {
        request.extensions_mut().insert(JobOutput(output));
    }

    Ok(next.run(Request::from_http(request)).await)
}

/// The bytes as text the database can hold, from the first whole character on.
fn readable(bytes: &[u8]) -> Option<String> {
    let continues = bytes.iter().take(3).take_while(|byte| *byte & 0xC0 == 0x80).count();
    let text = String::from_utf8_lossy(&bytes[continues..]).replace('\0', "");
    let text = text.trim_end();

    (!text.is_empty()).then(|| text.to_owned())
}
