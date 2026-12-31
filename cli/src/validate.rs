use crate::args::ValidateArgs;
use crate::console;
use crate::document::Document;
use crate::failure::{FINE, Outcome};
use crate::schema;
use crate::secrets::{self, Missing};

pub fn run(args: &ValidateArgs) -> Outcome {
    let mut document = Document::read(&args.files.files)?;
    let mut problems = secrets::fill(&mut document, Missing::Ignore).problems;
    problems.extend(schema::check(&document));
    document.refuse(&problems)?;

    let counts: Vec<String> = document
        .root
        .fields()
        .iter()
        .filter(|field| !field.value.items().is_empty())
        .map(|field| format!("{} {}", field.value.items().len(), field.name))
        .collect();
    console::print(&format!(
        "The files are fine: {}.",
        if counts.is_empty() {
            "nothing in them yet".into()
        } else {
            counts.join(", ")
        }
    ));

    Ok(FINE)
}
