use crate::actions::status_pages::Overall;
use crate::models::DisplayStatus;

const GREEN: &str = "#2da44e";
const AMBER: &str = "#bf8700";
const RED: &str = "#cf222e";
const BLUE: &str = "#0969da";
const GREY: &str = "#6e7781";

/// A small two-part image, such as "status | operational", for a README or website.
pub struct Badge {
    pub label: String,
    pub message: &'static str,
    pub color: &'static str,
}

impl Badge {
    pub fn for_page(label: String, overall: Overall) -> Self {
        let (message, color) = match overall {
            Overall::Operational => ("operational", GREEN),
            Overall::PartialOutage => ("partial outage", AMBER),
            Overall::MajorOutage => ("major outage", RED),
            Overall::Maintenance => ("maintenance", BLUE),
            Overall::Unknown => ("unknown", GREY),
        };

        Self { label, message, color }
    }

    pub fn for_monitor(label: String, status: DisplayStatus) -> Self {
        let (message, color) = match status {
            // Slow is something the team watches; to visitors the service is up, as on the status page itself.
            DisplayStatus::Up | DisplayStatus::Degraded => ("up", GREEN),
            DisplayStatus::Down => ("down", RED),
            DisplayStatus::Maintenance => ("maintenance", BLUE),
            DisplayStatus::Paused => ("paused", GREY),
            DisplayStatus::Pending => ("pending", GREY),
        };

        Self { label, message, color }
    }

    pub fn svg(&self) -> String {
        let label = escape(&self.label);
        let (label_width, message_width) = (text_width(&self.label) + 12, text_width(self.message) + 12);
        let width = label_width + message_width;
        let (label_x, message_x) = (label_width / 2, label_width + message_width / 2);
        let (label_length, message_length) = (label_width - 12, message_width - 12);
        let Self { message, color, .. } = self;

        format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="20" role="img" aria-label="{label}: {message}"><title>{label}: {message}</title><clipPath id="r"><rect width="{width}" height="20" rx="3"/></clipPath><g clip-path="url(#r)"><rect width="{label_width}" height="20" fill="#555"/><rect x="{label_width}" width="{message_width}" height="20" fill="{color}"/></g><g fill="#fff" text-anchor="middle" font-family="Verdana,Geneva,DejaVu Sans,sans-serif" font-size="11"><text x="{label_x}" y="14" textLength="{label_length}">{label}</text><text x="{message_x}" y="14" textLength="{message_length}">{message}</text></g></svg>"##
        )
    }
}

// Nothing on the server can measure text, so widths are estimated per character and `textLength` makes the browser fit the text to them...
fn text_width(text: &str) -> usize {
    text.chars()
        .map(|letter| match letter {
            'i' | 'j' | 'l' | 'I' | '.' | ',' | ':' | ';' | '\'' | '|' | '!' => 4,
            'f' | 't' | 'r' | ' ' | '-' | '(' | ')' => 5,
            'm' | 'w' | 'M' | 'W' | '@' | '%' => 11,
            letter if letter.is_ascii_uppercase() => 8,
            letter if letter.is_ascii() => 7,
            _ => 9,
        })
        .sum()
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
