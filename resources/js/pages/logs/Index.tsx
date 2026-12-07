import { Head, Link, router } from '@inertiajs/react';
import { CalendarRange, ChevronDown, ScrollText, Search, SignalHigh } from 'lucide-react';
import { useState, type FormEvent, type ReactNode } from 'react';

import { FilterMenu, inPlace } from '@/components/monitor-filters';
import { Segmented } from '@/components/segmented';
import { Input } from '@/components/ui/input';
import { AppLayout } from '@/layouts/app-layout';
import { formatDateTime } from '@/lib/format';
import { t, type MessageKey } from '@/lib/i18n';
import { cn } from '@/lib/utils';
import type { LogEntry, LogLevel } from '@/types';

type Tab = 'check' | 'alert' | 'change' | 'team' | 'api' | 'system';
type Period = '24h' | '7d' | '30d';

interface Props {
    entries: { data: LogEntry[]; next_page_url: string | null; prev_page_url: string | null };
    /** Ids of the subjects on this page that still have a page to open. */
    existing: string[];
    tab: Tab | null;
    level: LogLevel | null;
    period: Period | null;
    search: string | null;
    retention: { operational_days: number; audit_days: number };
}

interface Filters {
    tab: Tab | null;
    level: LogLevel | null;
    period: Period | null;
    search: string | null;
}

/** The log narrowed to these filters; they live in the URL so a view can be shared. */
function logsHref(filters: Filters): string {
    const params = new URLSearchParams();

    for (const key of ['tab', 'level', 'period', 'search'] as const) {
        const value = filters[key];

        if (value) {
            params.set(key, value);
        }
    }

    const query = params.toString();

    return query === '' ? '/logs' : `/logs?${query}`;
}

const levelStyles: Record<LogLevel, string> = {
    info: 'text-subtle',
    warning: 'text-status-degraded',
    error: 'text-status-down',
};

/** Where an entry's subject can be opened, for the kinds that have a page of their own. */
const subjectPaths: Record<string, (id: string) => string> = {
    monitor: (id) => `/monitors/${id}`,
    status_page: (id) => `/status-pages/${id}/edit`,
    channel: (id) => `/notifications/${id}/edit`,
    maintenance: (id) => `/maintenance/${id}/edit`,
};

const columns =
    'grid grid-cols-[minmax(0,1fr)] items-baseline gap-x-5 md:grid-cols-[9.5rem_4.5rem_minmax(0,1fr)_minmax(0,12rem)_1.5rem]';

export default function Index({ entries, existing, tab, level, period, search, retention }: Props) {
    const active: Filters = { tab, level, period, search };
    const isFiltered = Boolean(tab || level || period || search);

    const tabs = [
        { value: 'all', label: t('logs.tabs.all') },
        ...(['check', 'alert', 'change', 'team', 'api', 'system'] as const).map((value) => ({
            value,
            label: t(`logs.tabs.${value}`),
        })),
    ] as const;

    return (
        <>
            <Head title={t('logs.title')} />

            <div className="flex flex-wrap items-center justify-between gap-4">
                <div>
                    <h1 className="text-2xl font-semibold tracking-tight">{t('logs.title')}</h1>
                    <p className="mt-1 text-sm text-muted-foreground">{t('logs.description')}</p>
                </div>
                <Segmented
                    label={t('logs.tabs.label')}
                    value={tab ?? 'all'}
                    options={tabs}
                    onChange={(next) =>
                        router.visit(logsHref({ ...active, tab: next === 'all' ? null : next }), {
                            ...inPlace,
                            replace: true,
                        })
                    }
                />
            </div>

            <nav aria-label={t('logs.filters.label')} className="mt-4 flex flex-wrap items-center gap-1.5">
                <FilterMenu
                    icon={SignalHigh}
                    label={t('logs.filters.level')}
                    allLabel={t('logs.filters.allLevels')}
                    options={(['info', 'warning', 'error'] as const).map((value) => ({
                        value,
                        label: t(`logs.levels.${value}`),
                    }))}
                    value={level}
                    hrefFor={(next) => logsHref({ ...active, level: next as LogLevel | null })}
                />
                <FilterMenu
                    icon={CalendarRange}
                    label={t('logs.filters.period')}
                    allLabel={t('logs.filters.allTime')}
                    options={(['24h', '7d', '30d'] as const).map((value) => ({
                        value,
                        label: t(`logs.periods.${value}`),
                    }))}
                    value={period}
                    hrefFor={(next) => logsHref({ ...active, period: next as Period | null })}
                />
                <SearchField
                    key={search ?? ''}
                    value={search}
                    hrefFor={(next) => logsHref({ ...active, search: next })}
                />
                {isFiltered && (
                    <Link
                        href="/logs"
                        className="ml-1 rounded-sm text-xs text-muted-foreground underline-offset-4 outline-none hover:text-foreground hover:underline focus-visible:ring-[3px] focus-visible:ring-ring/50"
                    >
                        {t('logs.filters.clear')}
                    </Link>
                )}
            </nav>

            {entries.data.length === 0 ? (
                <div className="mt-6 flex flex-col items-center gap-3 rounded-xl border border-dashed px-6 py-20 text-center">
                    <span className="flex size-10 items-center justify-center rounded-full bg-accent text-muted-foreground">
                        <ScrollText className="size-5" />
                    </span>
                    <h2 className="font-medium">{t('logs.empty.title')}</h2>
                    <p className="max-w-sm text-sm text-muted-foreground">
                        {t(isFiltered ? 'logs.empty.filtered' : 'logs.empty.description')}
                    </p>
                </div>
            ) : (
                <div className="mt-6 rounded-xl border bg-card">
                    <div
                        className={`${columns} border-b px-5 py-2.5 text-xs font-medium tracking-wide text-subtle uppercase max-md:hidden`}
                    >
                        <span>{t('logs.columns.time')}</span>
                        <span>{t('logs.columns.level')}</span>
                        <span>{t('logs.columns.event')}</span>
                        <span>{t('logs.columns.actor')}</span>
                        <span />
                    </div>
                    <ul className="divide-y">
                        {entries.data.map((entry) => (
                            <Entry key={entry.id} entry={entry} canOpen={existing.includes(entry.subject_id ?? '')} />
                        ))}
                    </ul>
                    {(entries.prev_page_url || entries.next_page_url) && (
                        <div className="flex items-center justify-between border-t px-5 py-2.5 text-xs">
                            <PageLink href={entries.prev_page_url}>{t('logs.pagination.newer')}</PageLink>
                            <PageLink href={entries.next_page_url}>{t('logs.pagination.older')}</PageLink>
                        </div>
                    )}
                </div>
            )}

            <p className="mt-3 text-xs text-subtle">
                {t('logs.retention', { operational: retention.operational_days, audit: retention.audit_days })}
            </p>
        </>
    );
}

function Entry({ entry, canOpen }: { entry: LogEntry; canOpen: boolean }) {
    const [isOpen, setIsOpen] = useState(false);
    const details = Object.entries(entry.context).filter(([, value]) => value !== null && value !== '');
    const hasDetails = details.length > 0 || entry.ip !== null;

    return (
        <li className="relative px-5 py-3 text-sm">
            <div className={`${columns} gap-y-1`}>
                <time dateTime={entry.created_at} className="font-mono text-xs text-muted-foreground">
                    {formatDateTime(entry.created_at)}
                </time>
                <span className={cn('font-mono text-xs font-medium uppercase', levelStyles[entry.level])}>
                    {t(`logs.levels.${entry.level}`)}
                </span>
                <span className="min-w-0 wrap-anywhere">
                    <Sentence entry={entry} canOpen={canOpen} />
                </span>
                <span className="truncate text-muted-foreground">{actorLabel(entry)}</span>
                {hasDetails && (
                    <button
                        type="button"
                        aria-expanded={isOpen}
                        aria-label={t('logs.details.show')}
                        onClick={() => setIsOpen(!isOpen)}
                        className="justify-self-end rounded-sm text-subtle max-md:absolute max-md:top-3 max-md:right-5 outline-none hover:text-foreground focus-visible:ring-[3px] focus-visible:ring-ring/50"
                    >
                        <ChevronDown className={cn('size-4 transition-transform', isOpen && 'rotate-180')} />
                    </button>
                )}
            </div>
            {isOpen && (
                <dl className="mt-2 grid grid-cols-[minmax(0,1fr)] gap-x-5 gap-y-1 text-xs md:grid-cols-[9.5rem_minmax(0,1fr)]">
                    {details.map(([key, value]) => (
                        <Detail key={key} label={detailLabel(key)} value={formatValue(value)} />
                    ))}
                    {entry.ip && <Detail label={t('logs.details.ip')} value={entry.ip} />}
                </dl>
            )}
        </li>
    );
}

/** The entry's sentence, with its subject as a link while that still has a page to open. */
function Sentence({ entry, canOpen }: { entry: LogEntry; canOpen: boolean }) {
    // An event this version does not know, such as one retired since, still shows what it was.
    const key = `logs.events.${entry.event}` as MessageKey;
    const template = t(key, { count: formatValue(entry.context.count ?? '') });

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
        </>
    );
}

function actorLabel(entry: LogEntry): string {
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

function detailLabel(key: string): string {
    const message = `logs.details.${key}` as MessageKey;
    const label = t(message);

    return label === message ? key : label;
}

function formatValue(value: unknown): string {
    if (Array.isArray(value)) {
        return value.join(', ');
    }

    if (typeof value === 'string' || typeof value === 'number' || typeof value === 'boolean') {
        return String(value);
    }

    return JSON.stringify(value);
}

function Detail({ label, value }: { label: string; value: string }) {
    return (
        <>
            <dt className="text-subtle">{label}</dt>
            <dd className="min-w-0 font-mono wrap-anywhere text-muted-foreground">{value}</dd>
        </>
    );
}

function SearchField({ value, hrefFor }: { value: string | null; hrefFor: (value: string | null) => string }) {
    const [term, setTerm] = useState(value ?? '');

    const submit = (event: FormEvent) => {
        event.preventDefault();
        router.visit(hrefFor(term.trim() === '' ? null : term.trim()), inPlace);
    };

    return (
        <form onSubmit={submit} role="search" className="relative">
            <Search className="pointer-events-none absolute top-1/2 left-2.5 size-3.5 -translate-y-1/2 text-subtle" />
            <Input
                type="search"
                value={term}
                onChange={(event) => setTerm(event.target.value)}
                placeholder={t('logs.filters.search')}
                aria-label={t('logs.filters.search')}
                maxLength={100}
                className="h-7 w-48 rounded-full pl-8 text-xs"
            />
        </form>
    );
}

function PageLink({ href, children }: { href: string | null; children: ReactNode }) {
    if (!href) {
        return <span className="text-subtle/60">{children}</span>;
    }

    return (
        <Link
            href={href}
            preserveState
            className="font-medium text-muted-foreground underline-offset-4 outline-none hover:text-foreground hover:underline focus-visible:underline"
        >
            {children}
        </Link>
    );
}

Index.layout = (page: ReactNode) => <AppLayout>{page}</AppLayout>;
