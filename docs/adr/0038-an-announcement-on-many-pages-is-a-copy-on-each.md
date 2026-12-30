# 0038. An announcement on many pages is a copy on each

- Status: Accepted
- Date: 2026-12-30

## Context

An announcement belongs to one status page. Someone who runs a page for each of 200 clients wants to write one message about a broken host, and later change or resolve it everywhere. One client may still need other words, or be done earlier. Clients must not learn from their page that others exist.

## Decision

Every page keeps an announcement of its own. The public page, the feed, the emails and the API read that, as before. A row in `shared_announcements` holds what was written for all, and the announcements point to it.

Whether a page went its own way is not stored, but read from the differences:

- **Text.** A page whose title, details or level differ has a text of its own. A change for all pages leaves it alone, unless someone chooses to replace it. Only the announcements that person saw are replaced.
- **Resolving.** Resolving everywhere takes it off every page that still has it, whatever its text. All get the same moment, so that reopening skips a page that was resolved earlier.

Nothing is posted when the pages, or which of them are published, are not the ones the preview showed.

The shared id is left out of what the API returns. The copies differ up to a second in when they were posted, because visitors can read that moment.

## Consequences

- An edit of one page needs no extra step, also through the API, and undoing it by hand makes the page follow again.
- Someone who follows several of the pages gets an email for each, as before.
- Pages cannot be added to an announcement afterwards. Write another one for those.
- Two clients who compare their pages can still see that the words are the same.
- The log has one entry with the number of pages and emails, not one per page.

## Alternatives considered

- **One announcement linked to many pages.** Every public read, the feed, the emails and the API would have to change, and a page could not have words of its own.
- **A flag on a page that went its own way.** Every place that changes an announcement would have to set it, and it would stay after the difference is gone.
