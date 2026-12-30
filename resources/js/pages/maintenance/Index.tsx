import { EmptyState } from '@/components/empty-state';
import { Head, Link, router } from '@inertiajs/react';
import { Check, ChevronDown, Plus, Wrench } from 'lucide-react';
import { useEffect, useState } from 'react';
import type { ReactNode } from 'react';

import {
    AlertDialog,
    AlertDialogAction,
    AlertDialogCancel,
    AlertDialogContent,
    AlertDialogDescription,
    AlertDialogFooter,
    AlertDialogHeader,
    AlertDialogTitle,
} from '@/components/ui/alert-dialog';

import { inPlace } from '@/components/monitor-filters';
import { SearchInput } from '@/components/search-input';
import { Button } from '@/components/ui/button';
import { useIsAdmin } from '@/hooks/use-is-admin';
import { AppLayout } from '@/layouts/app-layout';
import { t } from '@/lib/i18n';
import { formatSchedule, formatSelector, formatWindow } from '@/lib/maintenance';
import { cn } from '@/lib/utils';
import type { MaintenanceWindowSummary } from '@/types/maintenance';

interface Props {
    /** What is in progress or still to come. */
    windows: MaintenanceWindowSummary[];
    /** A page of past windows, once they are unfolded. */
    past: {
        data: MaintenanceWindowSummary[];
        next_page_url: string | null;
        prev_page_url: string | null;
    } | null;
    past_count: number;
    search: string | null;
}

/** The list with this search and past windows unfolded or not; both live in the URL so a view can be shared. */
function listHref(search: string | null, isPastOpen: boolean): string {
    const params = new URLSearchParams();

    if (search) {
        params.set('search', search);
    }

    if (isPastOpen) {
        params.set('past', 'true');
    }

    return params.size === 0 ? '/maintenance' : `/maintenance?${params}`;
}

export default function Index({ windows, past, past_count, search }: Props) {
    const isAdmin = useIsAdmin();
    const isEmpty = windows.length === 0 && past_count === 0;
    const active = windows.filter((window) => window.state === 'active');
    // Upcoming work reads soonest first; the server sends everything latest first.
    const upcoming = windows
        .filter((window) => window.state === 'upcoming')
        .sort((a, b) => (a.next?.starts_at ?? '').localeCompare(b.next?.starts_at ?? ''));

    return (
        <>
            <Head title={t('maintenance.title')} />

            <div className="flex flex-wrap items-start justify-between gap-4">
                <div>
                    <h1 className="text-2xl font-semibold tracking-tight">{t('maintenance.title')}</h1>
                    <p className="mt-1 max-w-2xl text-sm text-muted-foreground">{t('maintenance.description')}</p>
                </div>
                {isAdmin && (
                    <Button asChild size="sm">
                        <Link href="/maintenance/create">
                            <Plus /> {t('maintenance.new')}
                        </Link>
                    </Button>
                )}
            </div>

            {isEmpty && !search ? (
                <EmptyState
                    className="mt-6"
                    icon={Wrench}
                    tone="maintenance"
                    title={t('maintenance.empty.title')}
                    description={t('maintenance.empty.description')}
                >
                    {isAdmin && (
                        <Button asChild size="sm" variant="outline">
                            <Link href="/maintenance/create">
                                <Plus /> {t('maintenance.new')}
                            </Link>
                        </Button>
                    )}
                </EmptyState>
            ) : (
                <>
                    <div className="mt-5 flex flex-wrap items-center gap-2">
                        <SearchField
                            key={search ?? ''}
                            value={search}
                            hrefFor={(next) => listHref(next, past !== null)}
                        />
                        {search && (
                            <Link
                                href={listHref(null, past !== null)}
                                className="rounded-sm text-xs text-muted-foreground underline-offset-4 outline-none hover:text-foreground hover:underline focus-visible:ring-[3px] focus-visible:ring-ring/50"
                            >
                                {t('maintenance.search.clear')}
                            </Link>
                        )}
                    </div>

                    {isEmpty && <p className="mt-6 text-sm text-muted-foreground">{t('maintenance.search.nothing')}</p>}

                    <WindowList title={t('maintenance.state.active')} windows={active} isAdmin={isAdmin} />
                    <WindowList title={t('maintenance.state.upcoming')} windows={upcoming} isAdmin={isAdmin} />

                    {past_count > 0 && (
                        <section className="mt-6">
                            <h2 className="mb-2 text-xs font-medium tracking-wide text-subtle uppercase">
                                <Link
                                    {...inPlace}
                                    href={listHref(search, past === null)}
                                    aria-expanded={past !== null}
                                    className="inline-flex items-center gap-1.5 rounded-sm outline-none hover:text-foreground focus-visible:ring-[3px] focus-visible:ring-ring/50"
                                >
                                    {t('maintenance.state.past')}
                                    <span className="font-mono">{past_count}</span>
                                    <ChevronDown
                                        className={cn('size-3.5 transition-transform', past !== null && 'rotate-180')}
                                    />
                                </Link>
                            </h2>
                            {past && <Rows windows={past.data} isAdmin={isAdmin} />}
                            {past && (past.prev_page_url || past.next_page_url) && (
                                <nav className="mt-2 flex items-center justify-between px-1 text-xs">
                                    <PageLink href={past.prev_page_url}>{t('logs.pagination.newer')}</PageLink>
                                    <PageLink href={past.next_page_url}>{t('logs.pagination.older')}</PageLink>
                                </nav>
                            )}
                        </section>
                    )}
                </>
            )}
        </>
    );
}

Index.layout = (page: ReactNode) => <AppLayout>{page}</AppLayout>;

function SearchField({ value, hrefFor }: { value: string | null; hrefFor: (value: string | null) => string }) {
    const [term, setTerm] = useState(value ?? '');

    return (
        <form
            role="search"
            onSubmit={(event) => {
                event.preventDefault();
                router.visit(hrefFor(term.trim() || null), inPlace);
            }}
        >
            <SearchInput
                label={t('maintenance.search.label')}
                value={term}
                onChange={setTerm}
                maxLength={100}
                className="w-72"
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
            {...inPlace}
            href={href}
            className="font-medium text-muted-foreground underline-offset-4 outline-none hover:text-foreground hover:underline focus-visible:underline"
        >
            {children}
        </Link>
    );
}

function WindowList(props: { title: string; windows: MaintenanceWindowSummary[]; isAdmin: boolean }) {
    if (props.windows.length === 0) {
        return null;
    }

    return (
        <section className="mt-6">
            <h2 className="mb-2 text-xs font-medium tracking-wide text-subtle uppercase">
                {props.title} <span className="ml-0.5 font-mono">{props.windows.length}</span>
            </h2>
            <Rows windows={props.windows} isAdmin={props.isAdmin} />
        </section>
    );
}

function Rows({ windows, isAdmin }: { windows: MaintenanceWindowSummary[]; isAdmin: boolean }) {
    return (
        <ul className="divide-y rounded-xl border bg-card">
            {windows.map((window) => (
                <WindowRow key={window.id} window={window} isAdmin={isAdmin} />
            ))}
        </ul>
    );
}

function WindowRow({ window, isAdmin }: { window: MaintenanceWindowSummary; isAdmin: boolean }) {
    return (
        <li className="flex flex-wrap items-start gap-4 px-5 py-4">
            <span
                className={cn(
                    'mt-1.5 size-2.5 shrink-0 rounded-full',
                    window.state === 'past' ? 'bg-status-paused' : 'bg-status-maintenance',
                )}
            />
            <div className="grid min-w-0 flex-1 gap-1">
                <span className={cn('font-medium', window.state === 'past' && 'text-muted-foreground')}>
                    {window.title}
                </span>
                {window.recurrence ? (
                    <>
                        <span className="font-mono text-xs text-muted-foreground">
                            {formatSchedule(window.recurrence)}
                        </span>
                        {window.next && (
                            <time dateTime={window.next.starts_at} className="text-xs text-muted-foreground">
                                {t(window.state === 'active' ? 'maintenance.now' : 'maintenance.next', {
                                    time: formatWindow(window.next.starts_at, window.next.ends_at),
                                })}
                            </time>
                        )}
                    </>
                ) : (
                    <time dateTime={window.starts_at} className="font-mono text-xs text-muted-foreground">
                        {formatWindow(window.starts_at, window.ends_at)}
                    </time>
                )}
                <Coverage window={window} />
                {window.description && <p className="text-sm text-muted-foreground">{window.description}</p>}
            </div>
            {isAdmin && (
                <div className="flex flex-wrap gap-2">
                    {window.state === 'active' && <FinishButton window={window} />}
                    {window.state === 'active' && !window.recurrence && (
                        <Button
                            variant="outline"
                            size="sm"
                            aria-label={t('maintenance.extendLabel')}
                            onClick={() =>
                                router.post(
                                    `/maintenance/${window.id}/extension`,
                                    { minutes: 30 },
                                    { preserveScroll: true },
                                )
                            }
                        >
                            {t('maintenance.extend')}
                        </Button>
                    )}
                    {window.state === 'past' && !window.recurrence && (
                        <Button variant="outline" size="sm" asChild>
                            <Link href={`/maintenance/create?from=${window.id}`}>{t('maintenance.planAgain')}</Link>
                        </Button>
                    )}
                    <Button variant="outline" size="sm" asChild>
                        <Link href={`/maintenance/${window.id}/edit`}>{t('maintenance.edit')}</Link>
                    </Button>
                </div>
            )}
        </li>
    );
}

/** Which monitors, such as "Tag: acme · 37 monitors" or "184 monitors, 41 groups", which can be unfolded. */
function Coverage({ window }: { window: MaintenanceWindowSummary }) {
    const [isOpen, setIsOpen] = useState(false);

    if (window.all_monitors) {
        return <span className="text-xs text-subtle">{t('maintenance.allMonitors')}</span>;
    }

    const { chosen, selector, covered } = window;
    const isFolded = chosen.monitors > chosen.names.length;
    const names = isFolded
        ? [
              countOf('maintenance.monitors', chosen.monitors),
              chosen.groups > 0 && countOf('maintenance.groups', chosen.groups),
          ]
              .filter(Boolean)
              .join(', ')
        : chosen.names.join(', ');
    const parts = selector
        ? [
              formatSelector(selector),
              names && t('maintenance.alsoCovers', { monitors: names }),
              covered !== null && countOf('maintenance.monitors', covered),
          ]
        : [names];
    const text = parts.filter(Boolean).join(' · ');

    if (!isFolded) {
        return <span className="text-xs text-subtle">{text}</span>;
    }

    return (
        <div className="grid justify-items-start gap-2">
            <button
                type="button"
                aria-expanded={isOpen}
                onClick={() => setIsOpen(!isOpen)}
                className="flex items-center gap-1 rounded-sm text-left text-xs text-subtle outline-none hover:text-foreground focus-visible:ring-[3px] focus-visible:ring-ring/50"
            >
                {text}
                <ChevronDown className={cn('size-3.5 shrink-0 transition-transform', isOpen && 'rotate-180')} />
            </button>
            {isOpen && <ChosenMonitors windowId={window.id} />}
        </div>
    );
}

function countOf(key: 'maintenance.monitors' | 'maintenance.groups', count: number): string {
    return count === 1 ? t(`${key}.one`) : t(`${key}.other`, { count });
}

interface ChosenMonitor {
    id: string;
    name: string;
    group: string | null;
}

function ChosenMonitors({ windowId }: { windowId: string }) {
    const [monitors, setMonitors] = useState<ChosenMonitor[] | null>(null);
    const [hasFailed, setHasFailed] = useState(false);

    useEffect(() => {
        const request = new AbortController();

        fetch(`/maintenance/${windowId}/monitors`, {
            headers: { Accept: 'application/json' },
            signal: request.signal,
        })
            .then((response) => (response.ok ? response.json() : Promise.reject(new Error(response.statusText))))
            .then((answer: ChosenMonitor[]) => setMonitors(answer))
            .catch(() => setHasFailed(!request.signal.aborted));

        return () => request.abort();
    }, [windowId]);

    if (hasFailed) {
        return <p className="text-xs text-destructive">{t('maintenance.monitorsFailed')}</p>;
    }

    if (monitors === null) {
        return <p className="text-xs text-subtle">{t('maintenance.monitorsLoading')}</p>;
    }

    const groups = new Map<string | null, ChosenMonitor[]>();
    for (const monitor of monitors) {
        groups.set(monitor.group, [...(groups.get(monitor.group) ?? []), monitor]);
    }
    // By group name, with what is in no group last.
    const ordered = [...groups].sort(([a], [b]) => (a === null ? 1 : b === null ? -1 : a.localeCompare(b)));

    return (
        <dl className="grid max-h-72 w-full gap-2 overflow-y-auto rounded-md border bg-background px-3 py-2.5 text-xs">
            {ordered.map(([group, members]) => (
                <div key={group ?? ''}>
                    {group !== null && <dt className="font-medium">{group}</dt>}
                    <dd className="text-muted-foreground">{members.map((monitor) => monitor.name).join(', ')}</dd>
                </div>
            ))}
        </dl>
    );
}

/** The work is done before the window is over: end it now, so its monitors are watched again. */
function FinishButton({ window }: { window: MaintenanceWindowSummary }) {
    const [confirming, setConfirming] = useState(false);

    return (
        <>
            <Button size="sm" onClick={() => setConfirming(true)}>
                <Check /> {t('maintenance.finish')}
            </Button>
            <AlertDialog open={confirming} onOpenChange={setConfirming}>
                <AlertDialogContent>
                    <AlertDialogHeader>
                        <AlertDialogTitle>
                            {t('maintenance.finishConfirm.title', { name: window.title })}
                        </AlertDialogTitle>
                        <AlertDialogDescription>
                            {t(
                                window.recurrence
                                    ? 'maintenance.finishConfirm.recurring'
                                    : 'maintenance.finishConfirm.once',
                            )}
                        </AlertDialogDescription>
                    </AlertDialogHeader>
                    <AlertDialogFooter>
                        <AlertDialogCancel>{t('maintenance.finishConfirm.cancel')}</AlertDialogCancel>
                        <AlertDialogAction
                            variant="default"
                            onClick={() =>
                                router.post(`/maintenance/${window.id}/completion`, {}, { preserveScroll: true })
                            }
                        >
                            {t('maintenance.finishConfirm.confirm')}
                        </AlertDialogAction>
                    </AlertDialogFooter>
                </AlertDialogContent>
            </AlertDialog>
        </>
    );
}
