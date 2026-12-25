use laravel::crypt;
use laravel::db::{AssertSqlSafe, Transaction};
use laravel::str::Uuid;
use serde_json::Value;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("monitors", |table| {
            // The next moment a push monitor should hear from its job; `next_check_at` is when silence counts.
            table.timestamp("expected_at").nullable();
            // Set while the job says it is running, and then `next_check_at` is when it should be done.
            table.timestamp("run_started_at").nullable();
        })
        .await?;

    // How long a job took. A backup of twenty minutes would make nonsense of the response times.
    tx.schema()
        .alter("check_results", |table| {
            table.big_integer("run_ms").nullable();
        })
        .await?;

    // Push monitors carried the two retries every new monitor gets, which the form never showed for them. Each retry
    // waited a whole interval, so a daily job was reported missing on its third missed day.
    // What a monitor checks is encrypted, and one that was a push monitor before keeps its token, so each is opened.
    let monitors = tx
        .query("SELECT id, probe FROM monitors WHERE push_token IS NOT NULL AND retries > 0")
        .select_as::<(Uuid, String)>()
        .await?;

    for (id, probe) in monitors {
        // One that cannot be read was encrypted with another key, which is not for this migration to judge.
        let is_push = crypt::decrypt::<Value>(&probe).is_ok_and(|probe| probe["type"] == "push");

        if is_push {
            // The id came out of the database as a UUID, so the statement carries no outside input.
            tx.query(AssertSqlSafe(format!("UPDATE monitors SET retries = 0 WHERE id = '{id}'")))
                .statement()
                .await?;
        }
    }

    Ok(())
}
