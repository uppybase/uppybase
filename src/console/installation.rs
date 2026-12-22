use laravel::console::{Console, command};

use crate::actions::installation;

/// Let this server check, alert and back up. Retire or switch off the server that did so before.
#[command("installation:activate")]
async fn activate(
    /// Activate without asking for confirmation.
    #[arg(long)]
    force: bool,
    console: &mut Console,
) -> laravel::Result<u8> {
    if installation::is_active().await? {
        console.info("This server is active already.");

        return Ok(0);
    }

    let confirmed = force
        || console
            .confirm("Two active servers with the same data send every alert twice. Has the other one stopped?")
            .default(false)
            .await?;

    if !confirmed {
        console.info("Nothing changed.");

        return Ok(1);
    }

    installation::activate().await?;
    console.success("This server is active: it checks and alerts from now on.");

    Ok(0)
}

/// Stop this server's checks, alerts and backups because another server takes them over.
#[command("installation:retire")]
async fn retire(
    /// The address of the server that takes over, shown to people who still open this one.
    #[arg(long)]
    moved_to: Option<String>,
    console: &mut Console,
) -> laravel::Result<u8> {
    if !installation::retire(moved_to).await? {
        console.info("This server is retired already.");

        return Ok(0);
    }

    console.success("This server is retired: it checks nothing and sends no alerts.");
    console.note("Undo", "Run installation:activate to let it work again.");

    Ok(0)
}
