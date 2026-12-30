import { Link } from '@inertiajs/react';

import { formatDateTime } from '@/lib/format';
import { t, type MessageKey } from '@/lib/i18n';
import type { LogEntry } from '@/types';

/** Where an entry's subject can be opened, for the kinds that have a page of their own. */
const subjectPaths: Record<string, (id: string) => string> = {
    monitor: (id) => `/monitors/${id}`,
    group: (id) => `/groups/${id}`,
    service: (id) => `/services/${id}`,
    status_page: (id) => `/status-pages/${id}/edit`,
    channel: (id) => `/notifications/${id}/edit`,
    shared_announcement: (id) => `/announcements/${id}`,
    maintenance: (id) => `/maintenance/${id}/edit`,
    automation: (id) => `/automations/${id}/edit`,
};

/** Details whose values are one of a fixed set, never something a person typed. */
const worded = new Set(['alert', 'role', 'access', 'format', 'change']);

/** A message under `logs` when there is one for the key, so values this version does not know still show. */
function known(key: string): string | null {
    const message = t(key as MessageKey);

    return message === key ? null : message;
}

/** The entry's sentence, with its subject as a link while that still has a page to open. */
export function LogSentence({ entry, canOpen }: { entry: LogEntry; canOpen: boolean }) {
    const key = `logs.events.${entry.event}` as MessageKey;
    const template = t(key, { count: plain(entry.context.count ?? '') });

    // An event this version does not know, such as one retired since, still shows what it was.
    if (template === key) {
        return <span className="font-mono text-xs">{entry.event}</span>;
    }

    const [before, after] = template.split('{subject}');

    if (after === undefined) {
        return <>{template}</>;
    }

    const path = entry.subject_kind ? subjectPaths[entry.subject_kind] : undefined;
    const name = entry.subject_name ?? '';

    return (
        <>
            {before}
            {path && canOpen && entry.subject_id ? (
                <Link
                    href={path(entry.subject_id)}
                    className="font-medium underline-offset-4 outline-none hover:underline focus-visible:underline"
                >
                    {name}
                </Link>
            ) : (
                <span className="font-medium">{name}</span>
            )}
            {after}
            <ChangedFields entry={entry} />
        </>
    );
}

/** What of it was changed, right where the eye is. The values are not kept: some are secret. */
function ChangedFields({ entry }: { entry: LogEntry }) {
    const { fields } = entry.context;

    if (!Array.isArray(fields) || fields.length === 0) {
        return null;
    }

    return (
        <span className="text-muted-foreground">
            {': '}
            {fields.map((field) => known(`logs.fields.${field}`) ?? String(field)).join(', ')}
        </span>
    );
}

export function logActor(entry: LogEntry): string {
    switch (entry.actor_kind) {
        case 'system':
            return t('logs.actors.system');
        case 'unknown':
            return t('logs.actors.unknown');
        case 'api_key':
            return t('logs.actors.api_key', { name: entry.actor_name ?? '' });
        default:
            return entry.actor_name ?? '';
    }
}

/** The details worth a line of their own: what the sentence already says is left out. */
export function logDetails(entry: LogEntry): [string, unknown][] {
    const sentence = t(`logs.events.${entry.event}` as MessageKey);

    return Object.entries(entry.context).filter(
        ([key, value]) =>
            value !== null && value !== '' && key !== 'fields' && !(key === 'count' && sentence.includes('{count}')),
    );
}

export function LogDetails({ entry }: { entry: LogEntry }) {
    return (
        <dl className="grid grid-cols-[minmax(0,1fr)] gap-x-5 gap-y-1 text-xs md:grid-cols-[7rem_minmax(0,1fr)]">
            {logDetails(entry).map(([key, value]) => (
                <Detail key={key} label={known(`logs.details.${key}`) ?? key}>
                    {key === 'names' ? namesOf(entry, value) : <DetailValue name={key} value={value} />}
                </Detail>
            ))}
            {entry.ip && <Detail label={t('logs.details.ip')}>{entry.ip}</Detail>}
        </dl>
    );
}

/** A selection keeps only the first names, so the rest is counted. */
function namesOf(entry: LogEntry, names: unknown): string {
    const { count } = entry.context;
    const left = Array.isArray(names) && typeof count === 'number' ? count - names.length : 0;

    return left > 0 ? t('logs.details.more', { names: plain(names), count: left }) : plain(names);
}

function Detail({ label, children }: { label: string; children: React.ReactNode }) {
    return (
        <>
            <dt className="text-subtle">{label}</dt>
            <dd className="min-w-0 font-mono wrap-anywhere text-muted-foreground max-md:mb-1.5">{children}</dd>
        </>
    );
}

function DetailValue({ name, value }: { name: string; value: unknown }) {
    if (name === 'incident_id' && typeof value === 'string') {
        return (
            <Link
                href={`/incidents/${value}`}
                className="font-sans text-foreground underline underline-offset-4 outline-none hover:no-underline focus-visible:ring-[3px] focus-visible:ring-ring/50"
            >
                {t('logs.details.openIncident')}
            </Link>
        );
    }

    if (typeof value === 'boolean') {
        return <>{t(value ? 'logs.details.yes' : 'logs.details.no')}</>;
    }

    if (typeof value === 'string') {
        if (name.endsWith('_at') && !Number.isNaN(Date.parse(value))) {
            return <time dateTime={value}>{formatDateTime(value)}</time>;
        }

        // Stored values such as `monitor.up` or `viewer` read better in words.
        return <>{(worded.has(name) ? known(`logs.values.${name}.${value}`) : null) ?? value}</>;
    }

    return <>{plain(value)}</>;
}

function plain(value: unknown): string {
    if (Array.isArray(value)) {
        return value.map(plain).join(', ');
    }

    if (typeof value === 'string' || typeof value === 'number' || typeof value === 'boolean') {
        return String(value);
    }

    return JSON.stringify(value);
}
