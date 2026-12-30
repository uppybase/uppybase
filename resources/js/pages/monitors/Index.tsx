import { EmptyState } from '@/components/empty-state';
import { Head, Link, router, usePage } from '@inertiajs/react';
import {
    Activity,
    ArrowUpDown,
    Check,
    ChevronRight,
    Filter,
    FolderClosed,
    MoreHorizontal,
    Pause,
    Play,
    Plus,
    Wrench,
} from 'lucide-react';
import { useEffect, useMemo, useRef, useState, type ReactNode } from 'react';

import { EngineWarning, type Engine } from '@/components/engine-warning';
import { MonitorFilters, filterHref, inPlace, type Filters } from '@/components/monitor-filters';
import {
    MonitorColumns,
    MonitorRow,
    ROW_HEIGHT,
    SLOW_MS,
    SelectBox,
    combine,
    type History,
    type ListedMonitor,
    type Statuses,
} from '@/components/monitor-rows';
import { SelectionBar, useMonitorSelection, type MonitorSelection } from '@/components/monitor-selection';
import { SelectionOutcome } from '@/components/selection-outcome';
import { StatusDot, statusLabel, type DisplayStatus } from '@/components/status-dot';
import { ServiceTabs } from '@/components/service-tabs';
import { Button } from '@/components/ui/button';
import { SearchInput } from '@/components/search-input';
import { WithTooltip } from '@/components/ui/tooltip';
import {
    DropdownMenu,
    DropdownMenuContent,
    DropdownMenuItem,
    DropdownMenuSeparator,
    DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { WindowedList } from '@/components/windowed-list';
import { useIsAdmin } from '@/hooks/use-is-admin';
import { useKept } from '@/hooks/use-kept';
import { UNGROUPED, useListPreferences, type ListPreferences } from '@/hooks/use-list-preferences';
import { useLive } from '@/hooks/use-live';
import { urlParam, useSearchInUrl } from '@/hooks/use-search-in-url';
import { useSteady } from '@/hooks/use-steady';
import { AppLayout } from '@/layouts/app-layout';
import { t } from '@/lib/i18n';
import { comparers, isSort, monitorSorts, type MonitorSort } from '@/lib/monitor-sort';
import { cn } from '@/lib/utils';
import type { Channel, ManagedBy, MonitorEnvironment, MonitorGroup, MonitorListing } from '@/types';
import type { Tag } from '@/types/tags';

/** A run of monitors shown together: one group, or (with `group` null) the monitors in none. */
interface Section {
    group: MonitorGroup | null;
    status: DisplayStatus;
}

interface Props {
    monitors: MonitorListing[];
    /** How each monitor stands, and the Unix time of its latest check. */
    statuses: Statuses;
    sections: Section[];
    /** Follows right after the page itself. */
    history?: History;
    tags: Tag[];
    tag: string | null;
    groups: MonitorGroup[];
    group: string | null;
    environments: MonitorEnvironment[];
    environment: string | null;
    /** The status the list is narrowed to. */
    status: DisplayStatus | null;
    /** The tools that keep monitors. */
    managers: ManagedBy[];
    /** The tool the list is narrowed to, or `by hand`. */
    managedBy: string | null;
    /** Every notification channel, once a dialog asked for them. */
    channels?: Channel[];
    /** How this person left the list. */
    preferences: ListPreferences;
    engine: Engine;
    /** Whether any service exists; viewers only get the way to them once one does. */
    hasServices: boolean;
}

/** Above this many monitors the list starts with the problems and folds the groups without one. */
const LARGE_FROM = 100;
/** Below this many monitors the whole list is in view and a search field is only clutter. */
const SEARCH_FROM = 5;
export default function Index({
    monitors: listings,
    statuses,
    sections,
    history: latestHistory,
    tags,
    tag,
    groups,
    group,
    environments,
    environment,
    status,
    managers,
    managedBy,
    channels,
    engine,
    hasServices,
}: Props) {
    useLive(['statuses', 'sections', 'engine']);
    useLive(['monitors', 'statuses', 'sections', 'history'], SLOW_MS);
    useReloadWhenOutdated(listings, statuses, sections);
    const history = useKept(latestHistory);
    const monitors = useMemo(() => combine(listings, statuses, history), [listings, statuses, history]);
    const isAdmin = useIsAdmin();
    const isGrouped = sections.some((section) => section.group !== null);
    const { preferences, chooseSort, chooseGroup } = useListPreferences();
    const inUrl = urlParam(usePage().url, 'sort');
    // An address someone shared or a choice made just now goes before what is remembered.
    const [asked, setAsked] = useState<MonitorSort | null>(isSort(inUrl) ? inUrl : null);
    const sort = asked ?? preferences.sort ?? (monitors.length > LARGE_FROM ? 'status' : 'name');
    const narrowed = { group, environment, tag, managed_by: managedBy, status, sort: asked };
    const [term, setTerm] = useSearchInUrl((search) => filterHref({ ...narrowed, search }));
    const active = { ...narrowed, search: term.trim() || null };
    const needle = term.trim().toLowerCase();
    // Status and name narrow the list here, so the counts above keep covering every monitor.
    const matching = monitors.filter(
        (monitor) =>
            (!status || monitor.status === status) &&
            (needle === '' ||
                monitor.name.toLowerCase().includes(needle) ||
                (monitor.target ?? '').toLowerCase().includes(needle)),
    );
    const listed = matching.map((monitor) => monitor.id);
    const picked = useMonitorSelection(listed, filterHref({ ...active, sort: null }));
    // Only admins act on monitors, so only they get checkboxes.
    const selection = isAdmin ? picked : null;
    const list = useRef<HTMLDivElement>(null);
    const arrangement = useSteady(
        useMemo(() => arrange(monitors, sort), [monitors, sort]),
        `${filterHref(active)} ${sort} ${Boolean(history)}`,
        list,
        picked.ids.length > 0,
        isSameArrangement,
    );
    const ordered = inOrder(matching, arrangement.order);
    const opensItself = (group: string) => ordered.length <= LARGE_FROM || arrangement.troubled.includes(group);
    const isOpen = (group: string) => preferences.groups[group] ?? opensItself(group);

    return (
        <>
            <Head title={t('monitors.title')} />

            <div className="flex flex-wrap items-center justify-between gap-4">
                <div className="flex flex-wrap items-center gap-4">
                    <h1 className="text-2xl font-semibold tracking-tight">{t('monitors.title')}</h1>
                    {(hasServices || isAdmin) && <ServiceTabs />}
                </div>
                <div className="flex flex-wrap items-center gap-x-6 gap-y-3">
                    {monitors.length > 0 && <StatusCounts monitors={monitors} active={active} />}
                    {monitors.length > 1 && (
                        <SortMenu
                            sort={sort}
                            onChoose={(next) => {
                                setAsked(next);
                                chooseSort(next);
                            }}
                        />
                    )}
                    {isAdmin && <NewMonitorButton />}
                </div>
            </div>

            <div className="mt-4 flex flex-wrap items-center gap-x-3 gap-y-2">
                {monitors.length > SEARCH_FROM && (
                    <div role="search">
                        <SearchInput label={t('monitors.search')} value={term} onChange={setTerm} className="w-48" />
                    </div>
                )}
                <MonitorFilters
                    groups={groups.map(({ name }) => name)}
                    environments={environments.map(({ name }) => name)}
                    tags={tags}
                    managers={managers}
                    active={active}
                />
            </div>

            {!(engine.scheduler && engine.worker) && <EngineWarning engine={engine} />}

            {monitors.length === 0 ? (
                <NoMonitors isAdmin={isAdmin} />
            ) : ordered.length === 0 ? (
                <p className="mt-6 rounded-xl border border-dashed px-6 py-12 text-center text-sm text-muted-foreground">
                    {t('monitors.noMatch')}{' '}
                    <Link
                        href={filterHref({ ...active, status: null, search: null })}
                        preserveScroll
                        preserveState
                        onClick={() => setTerm('')}
                        className="font-medium text-brand hover:underline"
                    >
                        {t('monitors.showAll')}
                    </Link>
                </p>
            ) : (
                <div ref={list} className="isolate mt-6 rounded-xl border bg-card">
                    <MonitorColumns>
                        {selection && (
                            <SelectBox
                                ids={listed}
                                selection={selection}
                                label={t('monitors.selection.selectAll')}
                                isEverything
                            />
                        )}
                    </MonitorColumns>
                    {/* A new filter swaps the rows in place with a short fade; polling keeps the key and stays still. */}
                    <div
                        key={filterHref({ ...active, search: null, sort: null })}
                        className="animate-in duration-200 fade-in motion-reduce:animate-none"
                    >
                        {isGrouped ? (
                            <Sections
                                sections={sections}
                                monitors={ordered}
                                sort={sort}
                                isAdmin={isAdmin}
                                selection={selection}
                                isOpen={isOpen}
                                // Back at what the list does by itself is no choice to remember.
                                onToggle={(group) =>
                                    chooseGroup(group, opensItself(group) === !isOpen(group) ? null : !isOpen(group))
                                }
                            />
                        ) : (
                            <WindowedList items={ordered} rowHeight={ROW_HEIGHT} rowsClassName="divide-y">
                                {(monitor) => (
                                    <MonitorRow
                                        key={monitor.id}
                                        monitor={monitor}
                                        isAdmin={isAdmin}
                                        selection={selection}
                                    />
                                )}
                            </WindowedList>
                        )}
                    </div>
                </div>
            )}

            {selection && (
                <>
                    {/* Room under the list, so the bar never covers the last row. */}
                    {selection.ids.length > 0 && <div aria-hidden className="h-20" />}
                    <SelectionBar
                        selection={selection}
                        listed={ordered}
                        filters={active}
                        labelsHref={labelsHref({ groups, tags, environments }, active)}
                        groups={groups.map(({ name }) => name)}
                        environments={environments.map(({ name }) => name)}
                        tags={tags.map(({ name }) => name)}
                        channels={channels}
                    />
                    <SelectionOutcome />
                </>
            )}
        </>
    );
}

Index.layout = (page: ReactNode) => <AppLayout>{page}</AppLayout>;

/** The order of the rows, and the groups that open by themselves because something in them needs a look. */
interface Arrangement {
    /** By id; `null` leaves the order of the server, which is by name. */
    order: string[] | null;
    troubled: string[];
}

function arrange(monitors: ListedMonitor[], sort: MonitorSort): Arrangement {
    const troubled = monitors
        .filter(({ status }) => status === 'down' || status === 'degraded')
        .map((monitor) => monitor.group?.id ?? UNGROUPED);

    return {
        order: sort === 'name' ? null : monitors.toSorted(comparers[sort]).map(({ id }) => id),
        troubled: [...new Set(troubled)].sort(),
    };
}

function isSameArrangement(a: Arrangement, b: Arrangement): boolean {
    const isSame = (left: string[], right: string[]) =>
        left.length === right.length && left.every((id, index) => id === right[index]);

    return isSame(a.order ?? [], b.order ?? []) && isSame(a.troubled, b.troubled);
}

/** A monitor that was added since the order was made goes last. */
function inOrder(monitors: ListedMonitor[], order: string[] | null): ListedMonitor[] {
    if (order === null) {
        return monitors;
    }

    const places = new Map(order.map((id, index) => [id, index]));
    const place = ({ id }: ListedMonitor) => places.get(id) ?? order.length;

    return monitors.toSorted((a, b) => place(a) - place(b));
}

/** Maintenance for all that the filters show, when they are labels a window can follow. Otherwise `null`. */
function labelsHref(known: Pick<Props, 'groups' | 'tags' | 'environments'>, active: Filters): string | null {
    const isOnlyLabels = !active.managed_by && !active.status && !active.search;
    const labels = {
        group: known.groups.find(({ name }) => name === active.group)?.id,
        tag: known.tags.find(({ name }) => name === active.tag)?.id,
        environment: known.environments.find(({ name }) => name === active.environment)?.id,
    };
    const chosen = Object.entries(labels).filter((label): label is [string, string] => label[1] !== undefined);

    return isOnlyLabels && chosen.length > 0 ? `/maintenance/create?${new URLSearchParams(chosen)}` : null;
}

/** Fetches the monitors as soon as the statuses tell that one was added, removed or put in another group's place. */
function useReloadWhenOutdated(listings: MonitorListing[], statuses: Statuses, sections: Section[]) {
    useEffect(() => {
        const listed = new Set(listings.map((listing) => listing.group?.id));
        const current = new Set(sections.map((section) => section.group?.id));
        const isOutdated =
            listings.length !== Object.keys(statuses).length ||
            listings.some((listing) => !(listing.id in statuses)) ||
            listed.size !== current.size ||
            [...current].some((group) => !listed.has(group));

        if (isOutdated) {
            router.reload({ only: ['monitors', 'statuses', 'sections', 'groups', 'environments', 'tags', 'history'] });
        }
    }, [listings, statuses, sections]);
}

function Sections({
    sections,
    monitors,
    sort,
    isAdmin,
    selection,
    isOpen,
    onToggle,
}: {
    sections: Section[];
    monitors: ListedMonitor[];
    sort: MonitorSort;
    isAdmin: boolean;
    selection: MonitorSelection | null;
    isOpen: (group: string) => boolean;
    onToggle: (group: string) => void;
}) {
    // The monitors arrive in the order the viewer chose; each group keeps that order...
    const members = new Map<string, ListedMonitor[]>();

    for (const monitor of monitors) {
        const key = monitor.group?.id ?? UNGROUPED;
        const run = members.get(key);

        if (run) {
            run.push(monitor);
        } else {
            members.set(key, [monitor]);
        }
    }

    const statusOf = new Map(sections.map((section) => [section.group?.id ?? UNGROUPED, section.status]));
    const byName = [...statusOf.keys()].filter((key) => members.has(key));
    // A group goes where its first monitor goes, so the one with the outage is not below the fold. By name the
    // groups keep their own order. Monitors without a group are what is left over, so they close the list instead
    // of splitting the groups. A search or status filter can leave a group without a monitor to show.
    const ordered = sort === 'name' ? byName : [...members.keys()];
    const arranged = [...ordered.filter((key) => key !== UNGROUPED), ...ordered.filter((key) => key === UNGROUPED)];

    return (
        <div className="divide-y">
            {arranged.map((key, index) => (
                <GroupSection
                    key={key}
                    id={key}
                    group={members.get(key)![0].group}
                    status={statusOf.get(key) ?? 'pending'}
                    members={members.get(key)!}
                    total={monitors.length}
                    isFirst={index === 0}
                    isAdmin={isAdmin}
                    selection={selection}
                    isCollapsed={!isOpen(key)}
                    onToggle={() => onToggle(key)}
                />
            ))}
        </div>
    );
}

function GroupSection({
    id,
    group,
    status,
    members,
    total,
    isFirst,
    isAdmin,
    selection,
    isCollapsed,
    onToggle,
}: {
    id: string;
    group: MonitorGroup | null;
    status: DisplayStatus;
    members: ListedMonitor[];
    /** How many monitors all groups together show. */
    total: number;
    isFirst: boolean;
    isAdmin: boolean;
    selection: MonitorSelection | null;
    isCollapsed: boolean;
    onToggle: () => void;
}) {
    const name = group?.name ?? t('monitors.group.none');
    const listId = `section-${id}`;
    const count =
        members.length === 1
            ? t('monitors.group.count.one')
            : t('monitors.group.count.other', { count: members.length });

    return (
        <section aria-label={name}>
            <div className="flex min-h-11 items-center gap-2 bg-surface-raised/40 py-1.5 pr-3 pl-4">
                {selection && (
                    <SelectBox
                        ids={members.map((monitor) => monitor.id)}
                        selection={selection}
                        label={t('monitors.selection.selectGroup', { name })}
                        className="ml-1"
                    />
                )}
                <h2 className="min-w-0 flex-1">
                    <button
                        type="button"
                        aria-expanded={!isCollapsed}
                        aria-controls={listId}
                        onClick={onToggle}
                        className="flex w-full min-w-0 items-center gap-2.5 rounded-sm py-1 text-left outline-none focus-visible:ring-[3px] focus-visible:ring-ring/50"
                    >
                        <ChevronRight
                            aria-hidden
                            className={cn(
                                'size-4 shrink-0 text-muted-foreground transition-transform motion-reduce:transition-none',
                                !isCollapsed && 'rotate-90',
                            )}
                        />
                        <StatusDot status={status} still />
                        <span className="sr-only">{statusLabel(status)}</span>
                        <span className={cn('truncate text-sm font-semibold', !group && 'text-muted-foreground')}>
                            {name}
                        </span>
                        <span className="shrink-0 text-xs text-muted-foreground tabular-nums">{count}</span>
                        {isCollapsed && <FoldedCounts members={members} />}
                    </button>
                </h2>
                {group && <GroupActions group={group} members={members} isAdmin={isAdmin} />}
            </div>
            <WindowedList
                items={members}
                total={total}
                startsBelow={!isFirst}
                rowHeight={ROW_HEIGHT}
                id={listId}
                hidden={isCollapsed}
                className="border-t"
                rowsClassName="divide-y"
            >
                {(monitor) => <MonitorRow key={monitor.id} monitor={monitor} isAdmin={isAdmin} selection={selection} />}
            </WindowedList>
        </section>
    );
}

/** What a folded group hides: how many are in each status that is not simply up. */
function FoldedCounts({ members }: { members: ListedMonitor[] }) {
    return (
        <span className="flex min-w-0 flex-wrap items-center gap-x-3 text-xs text-muted-foreground tabular-nums">
            {(['down', 'degraded', 'maintenance', 'pending', 'paused'] as const).map((status) => {
                const count = members.filter((monitor) => monitor.status === status).length;

                return (
                    count > 0 && (
                        <span key={status} className="flex items-center gap-1.5">
                            <StatusDot status={status} still />
                            {count} <span className="max-sm:sr-only">{statusLabel(status)}</span>
                        </span>
                    )
                );
            })}
        </span>
    );
}

function GroupActions({
    group,
    members,
    isAdmin,
}: {
    group: MonitorGroup;
    members: ListedMonitor[];
    isAdmin: boolean;
}) {
    const pausedCount = members.filter((monitor) => monitor.paused).length;
    const url = `/groups/${group.id}/pause`;

    return (
        <DropdownMenu>
            <DropdownMenuTrigger asChild>
                <Button variant="ghost" size="icon-sm" aria-label={t('monitors.group.actions', { name: group.name })}>
                    <MoreHorizontal />
                </Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end">
                <DropdownMenuItem onSelect={() => router.visit(`/groups/${group.id}`)}>
                    <FolderClosed /> {t('monitors.group.open')}
                </DropdownMenuItem>
                <DropdownMenuItem onSelect={() => router.visit(filterHref({ group: group.name }), inPlace)}>
                    <Filter /> {t('monitors.group.only')}
                </DropdownMenuItem>
                {isAdmin && (
                    <>
                        <DropdownMenuSeparator />
                        <DropdownMenuItem onSelect={() => router.visit(`/maintenance/create?group=${group.id}`)}>
                            <Wrench /> {t('monitors.group.planMaintenance')}
                        </DropdownMenuItem>
                        <DropdownMenuItem
                            disabled={pausedCount === members.length}
                            onSelect={() => router.visit(url, { method: 'post', preserveScroll: true })}
                        >
                            <Pause /> {t('monitors.group.pause')}
                        </DropdownMenuItem>
                        <DropdownMenuItem
                            disabled={pausedCount === 0}
                            onSelect={() => router.visit(url, { method: 'delete', preserveScroll: true })}
                        >
                            <Play /> {t('monitors.group.resume')}
                        </DropdownMenuItem>
                    </>
                )}
            </DropdownMenuContent>
        </DropdownMenu>
    );
}

function SortMenu({ sort, onChoose }: { sort: MonitorSort; onChoose: (sort: MonitorSort) => void }) {
    const label = t('monitors.sort.current', { sort: t(`monitors.sort.${sort}`) });

    return (
        <DropdownMenu>
            <WithTooltip label={label}>
                <DropdownMenuTrigger asChild>
                    <Button variant="outline" size="icon-sm" aria-label={label}>
                        <ArrowUpDown />
                    </Button>
                </DropdownMenuTrigger>
            </WithTooltip>
            <DropdownMenuContent align="end" className="min-w-52">
                {monitorSorts.map((option) => (
                    <DropdownMenuItem key={option} onSelect={() => onChoose(option)}>
                        <Check className={cn(option !== sort && 'invisible')} /> {t(`monitors.sort.${option}`)}
                    </DropdownMenuItem>
                ))}
            </DropdownMenuContent>
        </DropdownMenu>
    );
}

/** How many monitors are in each status; a count narrows the list to that status, and a second click lifts it. */
function StatusCounts({ monitors, active }: { monitors: ListedMonitor[]; active: Filters }) {
    const order: DisplayStatus[] = ['up', 'degraded', 'down', 'maintenance', 'pending', 'paused'];

    return (
        <ul className="flex flex-wrap items-center gap-x-4 gap-y-1 text-sm text-muted-foreground">
            {order.map((status) => {
                const count = monitors.filter((monitor) => monitor.status === status).length;

                return (
                    count > 0 && (
                        <li key={status}>
                            <Link
                                href={filterHref({ ...active, status: active.status === status ? null : status })}
                                preserveScroll
                                preserveState
                                aria-current={active.status === status ? 'true' : undefined}
                                className={cn(
                                    '-mx-2 flex items-center gap-2 rounded-full px-2 py-0.5 outline-none hover:bg-muted hover:text-foreground focus-visible:ring-[3px] focus-visible:ring-ring/50',
                                    active.status === status && 'bg-brand-soft text-brand hover:bg-brand-soft',
                                )}
                            >
                                <StatusDot status={status} />
                                <span className="font-mono text-foreground tabular-nums">{count}</span>
                                {statusLabel(status)}
                            </Link>
                        </li>
                    )
                );
            })}
        </ul>
    );
}

function NoMonitors({ isAdmin }: { isAdmin: boolean }) {
    return (
        <EmptyState
            className="mt-6"
            icon={Activity}
            title={t('monitors.empty.title')}
            description={t('monitors.empty.description')}
        >
            {isAdmin && <NewMonitorButton />}
        </EmptyState>
    );
}

function NewMonitorButton() {
    return (
        <Button asChild size="sm">
            <Link href="/monitors/create">
                <Plus /> {t('monitors.new')}
            </Link>
        </Button>
    );
}
