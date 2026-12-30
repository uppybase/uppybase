use laravel::console::{Console, PromptError, command};
use laravel::hash::Password;
use laravel::model::create;
use laravel::validation::{Validate, ValidationError};

use crate::actions::api_keys::{self, Issuer};
use crate::actions::installation;
use crate::actions::logs::{self, Event};
use crate::actions::takeover::Progress;
use crate::models::{ApiAccess, InstallationRole, KeyLifetime, Role, User};

/// A password is a secret, so it comes from the environment or a hidden prompt and never from an
/// argument, which would show in the process list and the shell's history.
const PASSWORD_VARIABLE: &str = "UPPYBASE_ADMIN_PASSWORD";

#[derive(Validate)]
struct NewAdmin {
    #[validate(required, max_length(255))]
    name: String,
    #[validate(required, email, max_length(255))]
    email: String,
    #[validate(required, password)]
    password: Password,
}

#[derive(Validate)]
struct NewKey {
    #[validate(required, max_length(255))]
    name: String,
}

/// Create an admin account. Someone who is an admin already is left as they are, password included.
#[command("admin:create")]
async fn create_admin(
    /// The email address the admin signs in with.
    #[arg(long)]
    email: String,
    /// The name the team sees.
    #[arg(long, default_value = "Admin")]
    name: String,
    /// Only do something while nobody has an account yet.
    #[arg(long)]
    first: bool,
    console: &mut Console,
) -> laravel::Result<u8> {
    if is_being_copied(console).await? {
        // The copy brings accounts along, so a script that only wants a first one has nothing to do here...
        return Ok(u8::from(!first));
    }

    if first && User::query().exists().await? {
        console.info("Someone has an account already. Nothing changed.");

        return Ok(0);
    }

    let email = email.trim().to_lowercase();

    if let Some(user) = User::first_where(User::email.eq(&email)).await? {
        // Making them an admin would hand out rights that someone chose not to give...
        if !user.is_admin() {
            console.error(format!(
                "{email} is a viewer. An admin can change that under Settings > Team."
            ));

            return Ok(1);
        }

        console.info(format!("{email} is an admin already. Nothing changed."));

        return Ok(0);
    }

    if would_be_lost(console).await? {
        return Ok(1);
    }

    let Some(password) = password(console).await? else {
        return Ok(1);
    };
    let admin = NewAdmin {
        name: name.trim().to_owned(),
        email,
        password: password.into(),
    };

    if !is_valid(&admin, console).await? {
        return Ok(1);
    }

    let admin = create!(User {
        name: &admin.name,
        email: &admin.email,
        email_verified_at: laravel::now(),
        password: &admin.password,
        role: Role::Admin,
    })
    .await?;
    logs::record(Event::AdminCreated).on(&admin).by_system().await?;

    console.success(format!("{} can sign in as an admin.", admin.email));

    Ok(0)
}

/// Create a team API key and print its token, once, as the only thing on standard output.
#[command("api-key:create")]
async fn create_api_key(
    /// What the key is for, such as Terraform.
    name: String,
    /// What the key may do: read, also change things, or only its own maintenance around a deploy.
    #[arg(long, value_enum)]
    access: ApiAccess,
    /// How long the key works.
    #[arg(long, value_enum)]
    lifetime: KeyLifetime,
    /// Do nothing, and print nothing, when a team key with this name and access still works.
    #[arg(long)]
    if_missing: bool,
    console: &mut Console,
) -> laravel::Result<u8> {
    if is_being_copied(console).await? {
        return Ok(1);
    }

    let key = NewKey {
        name: name.trim().to_owned(),
    };

    if !is_valid(&key, console).await? {
        return Ok(1);
    }

    if let Some(existing) = api_keys::working_team_key(&key.name).await? {
        if if_missing && existing.access == access {
            console.info(format!("Team key {} exists already. Nothing changed.", key.name));

            return Ok(0);
        }

        console.error(match if_missing {
            true => format!("Team key {} exists already, with other access.", key.name),
            false => format!(
                "Team key {} exists already. Add --if-missing to leave it at that.",
                key.name
            ),
        });

        return Ok(1);
    }

    if would_be_lost(console).await? {
        return Ok(1);
    }

    let token = api_keys::issue(Issuer::Team { created_by: None }, &key.name, access, lifetime).await?;

    // Nobody can ask for the token again, so --quiet does not hide it.
    match console.is_quiet() {
        true => println!("{token}"),
        false => console.line(token),
    }
    console.success(format!("Created team key {}. The token is not shown again.", key.name));

    Ok(0)
}

/// Whether a copy from another server is running or stopped half way, when the tables may be missing.
async fn is_being_copied(console: &mut Console) -> laravel::Result<bool> {
    let is_running = Progress::current().await?.is_some_and(|progress| progress.is_running());
    let is_copying = is_running || installation::is_held().await?;

    if is_copying {
        console.error("This server is copying an installation from another server, which replaces what is here.");
    }

    Ok(is_copying)
}

/// Whether this server only holds a copy: a next copy replaces what is made on standby, and nobody
/// uses what is made on a server that was left.
async fn would_be_lost(console: &mut Console) -> laravel::Result<bool> {
    let reason = match installation::role().await? {
        InstallationRole::Active => return Ok(false),
        InstallationRole::Standby => "This server is on standby, and the next copy replaces what you make here.",
        InstallationRole::Retired => "This server is retired: another one does the work now.",
    };

    console.error(reason);
    console.note(
        "Nothing changed",
        "Run this on the active server. If that is meant to be this one, run installation:activate first.",
    );

    Ok(true)
}

async fn password(console: &mut Console) -> laravel::Result<Option<String>> {
    if let Ok(password) = std::env::var(PASSWORD_VARIABLE) {
        return Ok(Some(password));
    }

    match console.password("Password for the new admin").required(true).await {
        Ok(password) => Ok(Some(password)),
        Err(PromptError::NonInteractive(_)) => {
            console.error(format!("Set {PASSWORD_VARIABLE} to the password for the new admin."));

            Ok(None)
        }
        Err(error) => Err(error.into()),
    }
}

async fn is_valid(input: &(impl Validate + Sync), console: &mut Console) -> laravel::Result<bool> {
    match input.validate().await {
        Ok(()) => Ok(true),
        Err(ValidationError::Invalid(errors)) => {
            for message in errors.errors().iter().flat_map(|(_, messages)| messages) {
                console.error(message);
            }

            Ok(false)
        }
        Err(ValidationError::Failed(error)) => Err(error),
    }
}
