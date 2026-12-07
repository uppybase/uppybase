use laravel::inertia::{self, Page, props};

use crate::automations::options::EditorOptions;
use crate::automations::{catalog, views};
use crate::http::handlers::automations::ensure_in_use;
use crate::models::{Flow, FlowRun, FlowVersion};

const SHOWN: u64 = 100;

pub async fn index(flow: Flow) -> laravel::Result<Page> {
    ensure_in_use(&flow)?;

    Ok(inertia::render(
        "automations/runs/Index",
        props! { automation => views::heading(&flow), runs => views::recent_runs(&flow, SHOWN).await? },
    ))
}

pub async fn show(flow: Flow, flow_run: FlowRun) -> laravel::Result<Page> {
    ensure_in_use(&flow)?;

    if flow_run.flow_id != flow.id {
        return Err(laravel::abort(404));
    }

    let version = FlowVersion::find_or_fail(flow_run.flow_version_id).await?;

    Ok(inertia::render(
        "automations/runs/Show",
        props! {
            automation => views::heading(&flow),
            version => views::version(version).await?,
            trace => views::trace(&flow_run).await?,
            catalog => catalog::definitions(),
            options => EditorOptions::load().await?,
        },
    ))
}
