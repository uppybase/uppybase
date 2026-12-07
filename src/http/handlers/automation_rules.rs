use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::validation::invalid;
use serde_json::Value;

use crate::actions::logs::{self, Event};
use crate::automations::flows;
use crate::automations::graph::{Scope, Targets};
use crate::automations::options::EditorOptions;
use crate::automations::rules::{Escalation, RuleForm};
use crate::automations::validation::GraphIssue;
use crate::automations::views;
use crate::http::handlers::automations::{self, ensure_in_use};
use crate::http::toast;
use crate::models::{Flow, User};

// The longest delays and intervals are 30 days, as on the canvas.
#[laravel::input]
#[validate(authenticated)]
pub struct RuleInput {
    #[validate(required, max_length(255))]
    name: String,
    scope: Value,
    targets: Value,
    #[validate(max_value(2_592_000), label = "delay")]
    delay_seconds: u32,
    #[validate(between(60, 2_592_000), label = "reminder interval")]
    remind_every_seconds: Option<u32>,
    #[validate(min_value(1), label = "number of reminders")]
    remind_max: Option<u32>,
    notify_recovery: bool,
    escalate: Option<EscalationInput>,
}

#[laravel::input]
pub struct EscalationInput {
    #[validate(between(60, 2_592_000), label = "time before escalating")]
    after_seconds: u32,
    targets: Value,
}

pub async fn create() -> laravel::Result<Page> {
    Ok(inertia::render(
        "automations/rules/Create",
        props! { automation => Value::Null, rule => RuleForm::default(), options => EditorOptions::load().await? },
    ))
}

/// Saves the rule as an automation that is live at once.
pub async fn store(
    Authenticated(user): Authenticated<User>,
    Valid(form): Valid<RuleInput>,
) -> laravel::Result<Redirect> {
    let flow = match flows::create_rule(form.rule()?, Some(user.id)).await? {
        Ok(flow) => flow,
        Err(issues) => return Err(refusal(&issues)),
    };

    logs::record(Event::RuleCreated).on(&flow).await?;
    toast::success("rule_created", &flow.name)?;

    Ok(redirect!(automations::index))
}

pub async fn edit(flow: Flow) -> laravel::Result<Page> {
    let rule = rule_of(&flow)?;

    Ok(inertia::render(
        "automations/rules/Edit",
        props! { automation => views::heading(&flow), rule, options => EditorOptions::load().await? },
    ))
}

pub async fn update(
    Authenticated(user): Authenticated<User>,
    mut flow: Flow,
    Valid(form): Valid<RuleInput>,
) -> laravel::Result<Redirect> {
    rule_of(&flow)?;

    if let Err(issues) = flows::update_rule(&mut flow, form.rule()?, Some(user.id)).await? {
        return Err(refusal(&issues));
    }

    logs::record(Event::RuleUpdated).on(&flow).await?;
    toast::success("rule_updated", &flow.name)?;

    Ok(redirect!(automations::index))
}

/// The form a flow was saved from. One that was redrawn on the canvas since is no rule any more.
fn rule_of(flow: &Flow) -> laravel::Result<RuleForm> {
    ensure_in_use(flow)?;

    flow.rule.clone().or_abort(404)
}

impl RuleInput {
    fn rule(self) -> laravel::Result<RuleForm> {
        let Ok(scope) = serde_json::from_value::<Scope>(self.scope) else {
            invalid!(scope => "Choose what this rule watches.");
        };
        let Ok(targets) = serde_json::from_value::<Targets>(self.targets) else {
            invalid!(targets => "Choose where this rule sends.");
        };
        let escalate = match self.escalate {
            Some(escalate) => {
                let Ok(targets) = serde_json::from_value::<Targets>(escalate.targets) else {
                    invalid!(escalate => "Choose where this rule escalates to.");
                };

                Some(Escalation {
                    after_seconds: escalate.after_seconds,
                    targets,
                })
            }
            None => None,
        };

        Ok(RuleForm {
            name: self.name.trim().to_owned(),
            scope,
            targets,
            delay_seconds: self.delay_seconds,
            remind_every_seconds: self.remind_every_seconds,
            remind_max: self.remind_max,
            notify_recovery: self.notify_recovery,
            escalate,
        })
    }
}

/// Tells the form which of its fields the graph's first problem comes from. The rule's graph names its
/// nodes after what they do, which is what points back at the field.
fn refusal(issues: &[GraphIssue]) -> laravel::Error {
    match refuse(issues) {
        Err(error) => error,
        Ok(()) => laravel::Error::msg("the rule was refused without a reason"),
    }
}

fn refuse(issues: &[GraphIssue]) -> laravel::Result<()> {
    let Some(issue) = issues.first() else {
        return Ok(());
    };

    let field = match issue.node_id.as_deref() {
        Some("trigger") => "scope",
        Some("delay") => "delay_seconds",
        Some("escalate" | "wait") => "escalate",
        Some("remind" | "remind_more") if issue.code == "invalid_config" => "remind_every_seconds",
        _ => "targets",
    };
    let message = match issue.code {
        "empty_scope" => "Choose what this rule watches.",
        "missing_targets" => "Choose at least one channel.",
        "unknown_channel" => "One of the chosen channels no longer exists.",
        "disabled_channel" => "One of the chosen channels is turned off.",
        _ if field == "scope" => "Something this rule watches no longer exists.",
        _ => "This rule cannot be saved the way it is set up.",
    };

    invalid!(field.to_owned() => message);
}
