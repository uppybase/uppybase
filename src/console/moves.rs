use laravel::console::{Console, command};

use crate::actions::installation;
use crate::actions::takeover::{self, Failure, Kind, Link, Progress};

/// The pairing code is a secret, so it comes from the environment or a hidden prompt and never
/// from an argument, which would show in the process list and the shell's history.
const CODE_VARIABLE: &str = "UPPYBASE_MOVE_CODE";

/// Ask the server you are moving from for the settings this one must start with. Prints lines for `.env`.
#[command("move:start")]
async fn start(
    /// The address of the server you are moving from, such as https://status.example.com.
    #[arg(long)]
    from: String,
    console: &mut Console,
) -> laravel::Result<u8> {
    let code = code(console).await?;

    let answer = async {
        let link = Link::new(&from, &code, false)?;
        let manifest = takeover::manifest(&link).await?;
        let key = takeover::key(&link).await?;

        Ok::<_, laravel::Error>((manifest, key))
    }
    .await;

    let (manifest, key) = match answer {
        Ok(answer) => answer,
        Err(error) => return explain(console, error),
    };

    // Only these lines go to standard output, so a script can append them to `.env` as they are.
    println!("APP_KEY={}", quoted(&key));
    for (name, value) in &manifest.settings {
        println!("{name}={}", quoted(value.as_str().unwrap_or_default()));
    }

    Ok(0)
}

/// Copy the installation from the server you are moving from. This server stands by afterwards.
#[command("move:pull")]
async fn pull(
    /// The address of the server you are moving from. Not needed once this server is paired.
    #[arg(long)]
    from: Option<String>,
    /// Keep this server's own APP_KEY and have the stored secrets sent apart.
    #[arg(long)]
    own_key: bool,
    console: &mut Console,
) -> laravel::Result<u8> {
    let link = match (Link::current().await?, from) {
        (Some(link), None) => link,
        (_, Some(from)) => {
            let code = code(console).await?;

            match takeover::connect(&from, &code, own_key).await {
                Ok((link, _)) => link,
                Err(error) => return explain(console, error),
            }
        }
        (None, None) => return explain(console, Failure::NoMove.into()),
    };

    console.info(format!("Copying from {}. This can take a while.", link.from));

    let progress = Progress::begin(Kind::Copy).await?;

    if let Err(error) = takeover::copy(&link, progress).await {
        return explain(console, error);
    }

    console.success("Copied. This server stands by: it checks nothing and sends no alerts.");
    console.note(
        "Next",
        "Open this server in the browser to rehearse, then take over there or with move:finish.",
    );

    Ok(0)
}

/// Take the work over: the other server stops, its last data comes here and this server starts.
#[command("move:finish")]
async fn finish(
    /// Where the old server reaches this one, to pass on what still arrives there. `APP_URL` when left out.
    #[arg(long)]
    address: Option<String>,
    /// Take over although the old server cannot reach this one. It then passes nothing on.
    #[arg(long)]
    without_passing_on: bool,
    /// Take over without asking for confirmation.
    #[arg(long)]
    force: bool,
    console: &mut Console,
) -> laravel::Result<u8> {
    let Some(link) = Link::current().await? else {
        return explain(console, Failure::NoMove.into());
    };

    let confirmed = force
        || console
            .confirm(format!(
                "{} stops checking and this server takes over. Continue?",
                link.from
            ))
            .default(false)
            .await?;

    if !confirmed {
        console.info("Nothing changed.");

        return Ok(1);
    }

    let address = address.unwrap_or_else(|| laravel::config().app.url.clone());
    let address = if without_passing_on {
        None
    } else {
        match takeover::ensure_reached_at(&link, &address).await {
            Ok(address) => Some(address),
            Err(error) => {
                console.note(
                    "Nothing changed",
                    "Run this again with --address and an address that leads to this server, or with --without-passing-on.",
                );

                return explain(console, error);
            }
        }
    };

    let progress = Progress::begin(Kind::Takeover).await?;

    if let Err(error) = takeover::take_over(&link, address, progress).await {
        console.note(
            "Rolled back",
            "The other server was told to start working again. Check its \"Move server\" page.",
        );

        return explain(console, error);
    }

    console.success("This server took over: it checks and alerts from now on.");
    console.note(
        "Next",
        format!(
            "Point your DNS at this server. Then set APP_URL to {} and restart, so this server answers on that address.",
            link.from
        ),
    );

    Ok(0)
}

/// Call the move off. The other server keeps working and this one stays on standby.
#[command("move:cancel")]
async fn cancel(console: &mut Console) -> laravel::Result<u8> {
    let Some(link) = Link::current().await? else {
        return explain(console, Failure::NoMove.into());
    };

    match takeover::cancel(&link).await {
        Ok(()) => console.success("The move is cancelled on both servers."),
        Err(error) => {
            console.info("The move is cancelled here.");
            console.note("Other server", format!("It could not be told: {error}"));
        }
    }

    Ok(0)
}

/// Show where the move to this server stands.
#[command("move:status")]
async fn status(console: &mut Console) -> laravel::Result<u8> {
    let role = installation::role().await?;

    match Link::current().await? {
        Some(link) => console.info(format!("Paired with {}.", link.from)),
        None => console.info("This server is not paired with another."),
    }
    console.note("Role", format!("{role:?}").to_lowercase());

    if let Some(progress) = Progress::current().await? {
        let state = match (&progress.error, progress.is_running()) {
            (Some(error), _) => format!("failed: {error}"),
            (None, true) => "running".to_owned(),
            (None, false) => "finished".to_owned(),
        };

        console.note(
            "Last run",
            format!("{:?} at step {:?}, {state}", progress.kind, progress.step).to_lowercase(),
        );
    }

    Ok(0)
}

async fn code(console: &mut Console) -> laravel::Result<String> {
    if let Ok(code) = std::env::var(CODE_VARIABLE) {
        return Ok(code);
    }

    Ok(console
        .password("Pairing code from the server you are moving from")
        .required(true)
        .await?)
}

fn explain(console: &mut Console, error: laravel::Error) -> laravel::Result<u8> {
    console.error(error.to_string());

    Ok(1)
}

// Compose reads a double-quoted value with these two escapes, and nothing else needs one.
fn quoted(value: &str) -> String {
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}
