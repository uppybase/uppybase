import { Time } from '@/components/time';
import { EmptyState } from '@/components/empty-state';
import { Head, Link, router, usePage } from '@inertiajs/react';
import { ArrowUp, CalendarRange, ChevronDown, Download, ScrollText, SignalHigh, UserRound, X } from 'lucide-react';
import { useState, type FormEvent, type MouseEvent, type ReactNode } from 'react';

import { LogDetails, logActor, logDetails, LogSentence } from '@/components/log-entry';
import { FilterMenu, inPlace } from '@/components/monitor-filters';
import { Segmented } from '@/components/segmented';
import {
    DropdownMenu,
    DropdownMenuContent,
    DropdownMenuItem,
    DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { SearchInput } from '@/components/search-input';
import { useLiveWhile } from '@/hooks/use-live';
import { AppLayout } from '@/layouts/app-layout';
import { byDay, dayLabel } from '@/lib/days';
import { formatDay } from '@/lib/format';
import { t } from '@/lib/i18n';
import { cn } from '@/lib/utils';
import type { LogEntry, LogLevel, MonitorGroup } from '@/types';

type Tab = 'check' | 'alert' | 'change' | 'team' | 'api' | 'system';
type Actor = 'user' | 'api_key' | 'system';
type Period = '24h' | '7d' | '30d';

interface Entries {
    data: LogEntry[];
    next_page_url: string | null;
    prev_page_url: string | null;
}

interface Props {
    entries: Entries;
    /** Ids of the subjects on this page that still have a page to open. */
    existing: string[];
    tab: Tab | null;
    level: LogLevel | null;
    actor: Actor | null;
    period: Period | null;
    search: string | null;
    /** The one monitor, channel or other subject the log is narrowed to. */
    subject: { id: string; name: string } | null;
    /** The group whose monitors, services and status pages the log is narrowed to. */
    group: MonitorGroup | null;
    retention: { operational_days: number; audit_days: number };
}

interface Filters {
    tab: Tab | null;
    level: LogLevel | null;
    actor: Actor | null;
    period: Period | null;
    search: string | null;
    subject: string | null;
    group: string | null;
}

function query(filters: Filters): string {
    const params = new URLSearchParams();

    for (const key of ['tab', 'level', 'actor', 'period', 'search', 'subject', 'group'] as const) {
        const value = filters[key];

        if (value) {
            params.set(key, value);
        }
    }

    return params.toString();
}

/** The log narrowed to these filters; they live in the URL so a view can be shared. */
function logsHref(filters: Filters): string {
    const params = query(filters);

    return params === '' ? '/logs' : `/logs?${params}`;
}

const levelDots: Record<LogLevel, string> = {
    info: 'bg-subtle/50',
    warning: 'bg-status-degraded',
    error: 'bg-status-down',
};

const columns =
    'grid grid-cols-[minmax(0,1fr)] items-baseline gap-x-5 md:grid-cols-[5.5rem_6.5rem_minmax(0,1fr)_minmax(0,12rem)_1.5rem]';

/**
 * What to show while the page keeps itself up to date. New entries wait behind a button, so the
 * list does not move under someone who is reading it.
 */
function useHeld(entries: Entries, existing: string[]) {
    const { url } = usePage();
    const [held, setHeld] = useState({ url, entries, existing, arrived: new Set<string>() });
    const isFirstPage = entries.prev_page_url === null;

    // Another page or other filters: that is a view of its own, shown as it comes.
    if (held.url !== url) {
        setHeld({ url, entries, existing, arrived: new Set() });
    }

    const shown = held.url === url ? held : { url, entries, existing, arrived: new Set<string>() };
    const top = shown.entries.data[0]?.id;
    const position = top === undefined ? entries.data.length : entries.data.findIndex((entry) => entry.id === top);
    // The entry on top is gone from the newest page when a whole page of new ones came in above it.
    const waiting = !isFirstPage ? 0 : position === -1 ? entries.data.length : position;

    const reveal = () => {
        const seen = new Set(shown.entries.data.map((entry) => entry.id));

        setHeld({
            url,
            entries,
            existing,
            arrived: new Set(entries.data.filter((entry) => !seen.has(entry.id)).map((entry) => entry.id)),
        });
    };

    return {
        entries: shown.entries,
        existing: shown.existing,
        arrived: shown.arrived,
        waiting,
        hasMoreWaiting: position === -1,
        isLive: isFirstPage,
        reveal,
    };
}

export default function Index({
    entries,
    existing,
    tab,
    level,
    actor,
    period,
    search,
    subject,
    group,
    retention,
}: Props) {
    const active: Filters = {
        tab,
        level,
        actor,
        period,
        search,
        subject: subject?.id ?? null,
        group: group?.id ?? null,
    };
    const isFiltered = Boolean(tab || level || actor || period || search || subject || group);
    const held = useHeld(entries, existing);
    useLiveWhile(held.isLive, ['entries', 'existing'], 10_000);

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
                <div className="flex items-center gap-3">
                    {held.isLive && (
                        <span className="flex items-center gap-1.5 font-mono text-xs text-muted-foreground">
                            <span className="size-1.5 rounded-full bg-brand motion-safe:animate-pulse" />
                            {t('logs.live')}
                        </span>
                    )}
                    <DownloadMenu filters={active} isEmpty={held.entries.data.length === 0} />
                </div>
            </div>

            <div className="mt-5">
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

            <nav aria-label={t('logs.filters.label')} className="mt-3 flex flex-wrap items-center gap-1.5">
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
                    icon={UserRound}
                    label={t('logs.filters.actor')}
                    allLabel={t('logs.filters.allActors')}
                    options={(['user', 'api_key', 'system'] as const).map((value) => ({
                        value,
                        label: t(`logs.actorKinds.${value}`),
                    }))}
                    value={actor}
                    hrefFor={(next) => logsHref({ ...active, actor: next as Actor | null })}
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
                {subject && (
                    <NarrowedTo
                        name={subject.name}
                        href={logsHref({ ...active, subject: null })}
                        removeLabel={t('logs.filters.removeSubject')}
                    />
                )}
                {group && (
                    <NarrowedTo
                        name={group.name}
                        href={logsHref({ ...active, group: null })}
                        removeLabel={t('logs.filters.removeGroup')}
                    />
                )}
                {isFiltered && (
                    <Link
                        href="/logs"
                        className="ml-1 rounded-sm text-xs text-muted-foreground underline-offset-4 outline-none hover:text-foreground hover:underline focus-visible:ring-[3px] focus-visible:ring-ring/50"
                    >
                        {t('logs.filters.clear')}
                    </Link>
                )}
            </nav>

            {held.waiting > 0 && (
                <button
                    type="button"
                    onClick={held.reveal}
                    className="mt-4 flex w-full items-center justify-center gap-2 rounded-lg border border-brand/40 bg-brand-soft px-4 py-2 text-sm font-medium text-brand transition-colors outline-none hover:border-brand/70 focus-visible:ring-[3px] focus-visible:ring-ring/50 motion-safe:animate-arrive"
                >
                    <ArrowUp className="size-4" />
                    {held.hasMoreWaiting
                        ? t('logs.waiting.many', { count: held.waiting })
                        : t(held.waiting === 1 ? 'logs.waiting.one' : 'logs.waiting.other', { count: held.waiting })}
                </button>
            )}

            {held.entries.data.length === 0 ? (
                <EmptyState
                    className="mt-4"
                    icon={ScrollText}
                    tone="muted"
                    title={t('logs.empty.title')}
                    description={t(isFiltered ? 'logs.empty.filtered' : 'logs.empty.description')}
                />
            ) : (
                <div className="mt-4 rounded-xl border bg-card">
                    <div
                        className={`${columns} rounded-t-xl border-b px-5 py-2.5 text-xs font-medium tracking-wide text-subtle uppercase max-md:hidden`}
                    >
                        <span>{t('logs.columns.time')}</span>
                        <span>{t('logs.columns.kind')}</span>
                        <span>{t('logs.columns.event')}</span>
                        <span>{t('logs.columns.actor')}</span>
                        <span />
                    </div>
                    {byDay(held.entries.data).map(([day, dayEntries]) => (
                        <section
                            key={day}
                            aria-label={formatDay(dayEntries[0].created_at)}
                            className="not-first-of-type:border-t"
                        >
                            <h2 className="sticky top-14 z-9 border-b bg-surface-raised/95 px-5 py-1.5 text-xs font-medium text-muted-foreground backdrop-blur max-md:[section:first-of-type>&]:rounded-t-xl">
                                {dayLabel(dayEntries[0].created_at)}
                            </h2>
                            <ul className="divide-y">
                                {dayEntries.map((entry) => (
                                    <Entry
                                        key={entry.id}
                                        entry={entry}
                                        canOpen={held.existing.includes(entry.subject_id ?? '')}
                                        isArrival={held.arrived.has(entry.id)}
                                    />
                                ))}
                            </ul>
                        </section>
                    ))}
                    {(held.entries.prev_page_url || held.entries.next_page_url) && (
                        <div className="flex items-center justify-between border-t px-5 py-2.5 text-xs">
                            <PageLink href={held.entries.prev_page_url}>{t('logs.pagination.newer')}</PageLink>
                            <PageLink href={held.entries.next_page_url}>{t('logs.pagination.older')}</PageLink>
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

function Entry({ entry, canOpen, isArrival }: { entry: LogEntry; canOpen: boolean; isArrival: boolean }) {
    const [isOpen, setIsOpen] = useState(false);
    const hasDetails = logDetails(entry).length > 0 || entry.ip !== null;

    // The whole row opens the details, except where it holds a link of its own.
    const toggle = (event: MouseEvent) => {
        if (hasDetails && !(event.target as HTMLElement).closest('a, button')) {
            setIsOpen(!isOpen);
        }
    };

    return (
        <li
            onClick={toggle}
            className={cn(
                'relative px-5 py-2.5 text-sm transition-colors',
                hasDetails && 'cursor-pointer hover:bg-surface-raised/50',
                isOpen && 'bg-surface-raised/40',
                isArrival && 'motion-safe:animate-arrive',
            )}
        >
            <div className={`${columns} gap-y-0.5`}>
                <Time value={entry.created_at} format="clock" className="font-mono text-xs text-muted-foreground" />
                <span className="flex items-center gap-2 text-xs text-muted-foreground">
                    <span className={cn('size-1.5 shrink-0 rounded-full', levelDots[entry.level])} />
                    {t(`logs.kinds.${entry.category}`)}
                    {entry.level !== 'info' && <span className="sr-only">, {t(`logs.levels.${entry.level}`)}</span>}
                </span>
                <span className={cn('min-w-0 wrap-anywhere', entry.level === 'error' && 'text-status-down')}>
                    <LogSentence entry={entry} canOpen={canOpen} />
                </span>
                <span className="truncate text-muted-foreground">{logActor(entry)}</span>
                {hasDetails && (
                    <button
                        type="button"
                        aria-expanded={isOpen}
                        aria-label={t('logs.details.show')}
                        onClick={() => setIsOpen(!isOpen)}
                        className="justify-self-end rounded-sm text-subtle outline-none hover:text-foreground focus-visible:ring-[3px] focus-visible:ring-ring/50 max-md:absolute max-md:top-3 max-md:right-5"
                    >
                        <ChevronDown className={cn('size-4 transition-transform', isOpen && 'rotate-180')} />
                    </button>
                )}
            </div>
            {isOpen && (
                <div className="mt-2.5 cursor-auto md:pl-[14.5rem]" onClick={(event) => event.stopPropagation()}>
                    <LogDetails entry={entry} />
                </div>
            )}
        </li>
    );
}

function DownloadMenu({ filters, isEmpty }: { filters: Filters; isEmpty: boolean }) {
    const href = (format: string) => `/logs/export?${[query(filters), `format=${format}`].filter(Boolean).join('&')}`;

    return (
        <DropdownMenu>
            <DropdownMenuTrigger
                disabled={isEmpty}
                className="flex h-8 items-center gap-1.5 rounded-md border bg-background px-3 text-xs font-medium text-muted-foreground transition-colors outline-none hover:text-foreground focus-visible:ring-[3px] focus-visible:ring-ring/50 disabled:pointer-events-none disabled:opacity-50"
            >
                <Download className="size-3.5" />
                {t('logs.download.label')}
                <ChevronDown className="size-3.5 opacity-70" />
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end" className="w-64">
                {(['csv', 'ndjson'] as const).map((format) => (
                    <DropdownMenuItem key={format} asChild>
                        {/* A file, so a plain link: Inertia would try to render the response as a page. */}
                        <a href={href(format)} download className="flex-col items-start gap-0.5">
                            <span className="font-medium">{t(`logs.download.${format}`)}</span>
                            <span className="text-xs text-muted-foreground">{t(`logs.download.${format}Hint`)}</span>
                        </a>
                    </DropdownMenuItem>
                ))}
            </DropdownMenuContent>
        </DropdownMenu>
    );
}

function SearchField({ value, hrefFor }: { value: string | null; hrefFor: (value: string | null) => string }) {
    const [term, setTerm] = useState(value ?? '');

    const submit = (event: FormEvent) => {
        event.preventDefault();
        router.visit(hrefFor(term.trim() === '' ? null : term.trim()), inPlace);
    };

    return (
        <form onSubmit={submit} role="search">
            <SearchInput label={t('logs.filters.search')} value={term} onChange={setTerm} maxLength={100} />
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

/** What the log is about, which a click lifts. */
function NarrowedTo({ name, href, removeLabel }: { name: string; href: string; removeLabel: string }) {
    return (
        <Link
            href={href}
            preserveState
            className="flex h-7 max-w-64 items-center gap-1.5 rounded-full bg-brand-soft pr-2 pl-3 text-xs font-medium text-brand outline-none focus-visible:ring-[3px] focus-visible:ring-ring/50"
        >
            <span className="truncate">{t('logs.filters.about', { name })}</span>
            <X className="size-3.5 shrink-0" aria-label={removeLabel} />
        </Link>
    );
}
