import { Head, Link, router } from '@inertiajs/react';
import {
    Activity,
    ArrowUpDown,
    Boxes,
    Check,
    ChevronRight,
    Filter,
    MoreHorizontal,
    Pause,
    Play,
    Plus,
    Search,
} from 'lucide-react';
import { useState, type ReactNode } from 'react';

import { EngineWarning, type Engine } from '@/components/engine-warning';
import { EnvironmentLabel } from '@/components/environment-label';
import { MonitorRowActions } from '@/components/monitor-actions';
import { MonitorFilters, filterHref, inPlace, type Filters } from '@/components/monitor-filters';
import { SelectionBar, useMonitorSelection, type MonitorSelection } from '@/components/monitor-selection';
import { StatusDot, displayStatus, statusLabel, type DisplayStatus } from '@/components/status-dot';
import { ServiceTabs } from '@/components/service-tabs';
import { TagList } from '@/components/tag-chip';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import { Input } from '@/components/ui/input';
import { WithTooltip } from '@/components/ui/tooltip';
import {
    DropdownMenu,
    DropdownMenuContent,
    DropdownMenuItem,
    DropdownMenuSeparator,
    DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { UptimeBar } from '@/components/uptime-bar';
import { useChangeCount } from '@/hooks/use-change-count';
import { useCollapsedSections } from '@/hooks/use-collapsed-sections';
import { useIsAdmin } from '@/hooks/use-is-admin';
import { useLive } from '@/hooks/use-live';
import { monitorSorts, useMonitorSort, type MonitorSort } from '@/hooks/use-monitor-sort';
import { AppLayout } from '@/layouts/app-layout';
import { formatDuration, formatRelative, formatUptime } from '@/lib/format';
import { t } from '@/lib/i18n';
import { cn } from '@/lib/utils';
import type { MonitorEnvironment, MonitorGroup, MonitorSummary } from '@/types';
import type { Tag } from '@/types/tags';

/** A run of monitors shown together: one group, or (with `group` null) the monitors in none. */
interface Section {
    group: MonitorGroup | null;
    status: DisplayStatus;
    monitor_ids: string[];
}

interface Props {
    monitors: MonitorSummary[];
    sections: Section[];
    tags: Tag[];
    tag: string | null;
    groups: MonitorGroup[];
    group: string | null;
    environments: MonitorEnvironment[];
    environment: string | null;
    /** The status the list is narrowed to. */
    status: DisplayStatus | null;
    engine: Engine;
    /** Whether any service exists; viewers only get the way to them once one does. */
    hasServices: boolean;
}

/** Below this many monitors the whole list is in view and a search field is only clutter. */
const SEARCH_FROM = 5;

// The last column holds each row's menu and lines up with the menu of a group heading. A tablet has no room
// for every figure next to a readable name, so the time of the last check waits for a wider screen.
const columns =
    'grid items-center gap-x-4 md:grid-cols-[minmax(0,1.5fr)_minmax(0,1fr)_4.5rem_4.5rem_2rem] md:pr-3 lg:gap-x-6 lg:grid-cols-[minmax(0,1.5fr)_minmax(0,1.8fr)_4.5rem_4.5rem_5.5rem_2rem]';

export default function Index({
    monitors,
    sections,
    tags,
    tag,
    groups,
    group,
    environments,
    environment,
    status,
    engine,
    hasServices,
}: Props) {
    useLive(['monitors', 'sections', 'engine']);
    const isAdmin = useIsAdmin();
    const isGrouped = sections.some((section) => section.group !== null);
    const { sort, choose, sorted } = useMonitorSort();
    const [term, setTerm] = useState('');
    const needle = term.trim().toLowerCase();
    const active = { group, environment, tag, status };
    // Status and name narrow the list here, so the counts above keep covering every monitor.
    const ordered = sorted(monitors).filter(
        (monitor) =>
            (!status || displayStatus(monitor) === status) &&
            (needle === '' ||
                monitor.name.toLowerCase().includes(needle) ||
                (monitor.target ?? '').toLowerCase().includes(needle)),
    );
    const listed = ordered.map((monitor) => monitor.id);
    const picked = useMonitorSelection(listed);
    // Only admins act on monitors, so only they get checkboxes.
    const selection = isAdmin ? picked : null;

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
                    {monitors.length > 1 && <SortMenu sort={sort} onChoose={choose} />}
                    {isAdmin && <NewMonitorButton />}
                </div>
            </div>

            <div className="mt-4 flex flex-wrap items-center gap-x-3 gap-y-2">
                {monitors.length > SEARCH_FROM && (
                    <div role="search" className="relative">
                        <Search className="pointer-events-none absolute top-1/2 left-2.5 size-3.5 -translate-y-1/2 text-subtle" />
                        <Input
                            type="search"
                            value={term}
                            onChange={(event) => setTerm(event.target.value)}
                            placeholder={t('monitors.search')}
                            aria-label={t('monitors.search')}
                            className="h-7 w-48 rounded-full pl-8 text-xs"
                        />
                    </div>
                )}
                <MonitorFilters
                    groups={groups.map(({ name }) => name)}
                    environments={environments.map(({ name }) => name)}
                    tags={tags}
                    active={active}
                />
            </div>

            {!(engine.scheduler && engine.worker) && <EngineWarning engine={engine} />}

            {monitors.length === 0 ? (
                <EmptyState isAdmin={isAdmin} />
            ) : ordered.length === 0 ? (
                <p className="mt-6 rounded-xl border border-dashed px-6 py-12 text-center text-sm text-muted-foreground">
                    {t('monitors.noMatch')}{' '}
                    <Link
                        href={filterHref({ group, environment, tag })}
                        preserveScroll
                        preserveState
                        onClick={() => setTerm('')}
                        className="font-medium text-brand hover:underline"
                    >
                        {t('monitors.showAll')}
                    </Link>
                </p>
            ) : (
                <div className="mt-6 rounded-xl border bg-card">
                    <div
                        className={`${columns} border-b px-5 py-2.5 text-xs font-medium tracking-wide text-subtle uppercase max-md:hidden`}
                    >
                        <span className="flex items-center gap-3">
                            {selection && (
                                <SelectBox
                                    ids={listed}
                                    selection={selection}
                                    label={t('monitors.selection.selectAll')}
                                />
                            )}
                            {t('monitors.columns.monitor')}
                        </span>
                        <span>{t('monitors.columns.history')}</span>
                        <span className="text-right">{t('monitors.columns.uptime')}</span>
                        <span className="text-right">{t('monitors.columns.response')}</span>
                        <span className="text-right max-lg:hidden">{t('monitors.columns.lastCheck')}</span>
                        <span />
                    </div>
                    {/* A new filter swaps the rows in place with a short fade; polling keeps the key and stays still. */}
                    <div
                        key={filterHref(active)}
                        className="animate-in duration-200 fade-in motion-reduce:animate-none"
                    >
                        {isGrouped ? (
                            <Sections
                                sections={sections}
                                monitors={ordered}
                                sort={sort}
                                isAdmin={isAdmin}
                                selection={selection}
                            />
                        ) : (
                            <ul className="divide-y">
                                {ordered.map((monitor) => (
                                    <MonitorRow
                                        key={monitor.id}
                                        monitor={monitor}
                                        isAdmin={isAdmin}
                                        selection={selection}
                                    />
                                ))}
                            </ul>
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
                        listed={listed}
                        groups={groups.map(({ name }) => name)}
                        tags={tags.map(({ name }) => name)}
                    />
                </>
            )}
        </>
    );
}

Index.layout = (page: ReactNode) => <AppLayout>{page}</AppLayout>;

function Sections({
    sections,
    monitors,
    sort,
    isAdmin,
    selection,
}: {
    sections: Section[];
    monitors: MonitorSummary[];
    sort: MonitorSort;
    isAdmin: boolean;
    selection: MonitorSelection | null;
}) {
    const { isCollapsed, toggle } = useCollapsedSections();
    // A group goes where its first monitor goes, so the one with the outage is not below the fold. By name the
    // groups keep their own order.
    const position = (section: Section) => {
        const first = monitors.findIndex((monitor) => section.monitor_ids.includes(monitor.id));

        return first === -1 ? monitors.length : first;
    };
    const ordered = sort === 'name' ? sections : sections.toSorted((a, b) => position(a) - position(b));
    // Monitors without a group are what is left over, so they close the list instead of splitting the groups.
    const arranged = [
        ...ordered.filter((section) => section.group !== null),
        ...ordered.filter((section) => section.group === null),
    ];

    return (
        <div className="divide-y">
            {arranged.map((section) => {
                const key = section.group?.id ?? 'ungrouped';

                // A search or status filter can leave a group without a monitor to show.
                if (!monitors.some((monitor) => section.monitor_ids.includes(monitor.id))) {
                    return null;
                }

                return (
                    <GroupSection
                        key={key}
                        id={key}
                        section={section}
                        // The monitors arrive in the order the viewer chose; a section keeps that order.
                        members={monitors.filter((monitor) => section.monitor_ids.includes(monitor.id))}
                        isAdmin={isAdmin}
                        selection={selection}
                        isCollapsed={isCollapsed(key)}
                        onToggle={() => toggle(key)}
                    />
                );
            })}
        </div>
    );
}

function GroupSection({
    id,
    section,
    members,
    isAdmin,
    selection,
    isCollapsed,
    onToggle,
}: {
    id: string;
    section: Section;
    members: MonitorSummary[];
    isAdmin: boolean;
    selection: MonitorSelection | null;
    isCollapsed: boolean;
    onToggle: () => void;
}) {
    const name = section.group?.name ?? t('monitors.group.none');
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
                        <StatusDot status={section.status} still />
                        <span className="sr-only">{statusLabel(section.status)}</span>
                        <span
                            className={cn('truncate text-sm font-semibold', !section.group && 'text-muted-foreground')}
                        >
                            {name}
                        </span>
                        <span className="shrink-0 text-xs text-muted-foreground tabular-nums">{count}</span>
                    </button>
                </h2>
                {section.group && <GroupActions group={section.group} members={members} isAdmin={isAdmin} />}
            </div>
            <ul id={listId} hidden={isCollapsed} className="divide-y border-t">
                {members.map((monitor) => (
                    <MonitorRow key={monitor.id} monitor={monitor} isAdmin={isAdmin} selection={selection} />
                ))}
            </ul>
        </section>
    );
}

function GroupActions({
    group,
    members,
    isAdmin,
}: {
    group: MonitorGroup;
    members: MonitorSummary[];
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
                <DropdownMenuItem onSelect={() => router.visit(filterHref({ group: group.name }), inPlace)}>
                    <Filter /> {t('monitors.group.only')}
                </DropdownMenuItem>
                {isAdmin && (
                    <>
                        <DropdownMenuSeparator />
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

const flashColors: Record<DisplayStatus, string> = {
    up: 'bg-status-up/15',
    down: 'bg-status-down/15',
    pending: 'bg-surface-raised',
    paused: 'bg-surface-raised',
    maintenance: 'bg-status-maintenance/15',
    degraded: 'bg-status-degraded/15',
};

function MonitorRow({
    monitor,
    isAdmin,
    selection,
}: {
    monitor: MonitorSummary;
    isAdmin: boolean;
    selection: MonitorSelection | null;
}) {
    const status = displayStatus(monitor);
    const uptime = formatUptime(monitor.uptime);
    const statusChanges = useChangeCount(status);
    const checks = useChangeCount(monitor.last_checked_at);
    const ticking = checks > 0 && 'motion-safe:animate-tick';

    return (
        <li
            className={cn(
                `${columns} group/row relative gap-y-3 px-5 py-4 transition-colors duration-200 hover:bg-surface-raised/50 has-[[data-state=open]]:bg-surface-raised/50`,
                selection?.isSelected(monitor.id) && 'bg-brand-soft hover:bg-brand/15',
            )}
        >
            {statusChanges > 0 && (
                <span
                    key={statusChanges}
                    aria-hidden
                    className={cn(
                        'pointer-events-none absolute inset-0 opacity-0 motion-safe:animate-flash',
                        flashColors[status],
                    )}
                />
            )}

            <div className="flex min-w-0 items-center gap-3 max-md:pr-9">
                {selection && (
                    <SelectBox
                        ids={[monitor.id]}
                        selection={selection}
                        label={t('monitors.selection.select', { name: monitor.name })}
                        // Above the row's link layer, so ticking the box never opens the monitor.
                        className="relative z-10"
                    />
                )}
                <StatusDot status={status} />
                <div className="min-w-0">
                    <div className="flex items-center gap-2">
                        <Link
                            href={`/monitors/${monitor.id}`}
                            style={{ viewTransitionName: `monitor-${monitor.id}` }}
                            className="truncate rounded-sm font-medium outline-none hover:underline focus-visible:ring-[3px] focus-visible:ring-ring/50"
                        >
                            {monitor.name}
                        </Link>
                        <span className="sr-only">{statusLabel(status)}</span>
                        {monitor.environment && (
                            <EnvironmentLabel
                                name={monitor.environment.name}
                                color={monitor.environment.color}
                                className="min-w-10 shrink-[99]"
                            />
                        )}
                        {status === 'paused' && (
                            <span className="rounded-full border px-1.5 text-[11px] text-muted-foreground">
                                {t('monitors.status.paused')}
                            </span>
                        )}
                        {status === 'maintenance' && (
                            <span className="rounded-full border border-status-maintenance/40 px-1.5 text-[11px] text-status-maintenance">
                                {t('maintenance.status')}
                            </span>
                        )}
                        <TagList tags={monitor.tags} className="min-w-0 shrink-[999] flex-nowrap overflow-hidden" />
                    </div>
                    <div className="flex items-center gap-1.5 font-mono text-xs text-muted-foreground">
                        {monitor.service && (
                            <>
                                <Link
                                    href={`/services/${monitor.service.id}`}
                                    aria-label={t('monitors.service.show', { name: monitor.service.name })}
                                    className="relative z-10 flex max-w-[45%] min-w-0 shrink-0 items-center gap-1 rounded-sm font-sans outline-none hover:text-foreground hover:underline focus-visible:ring-[3px] focus-visible:ring-ring/50"
                                >
                                    <Boxes className="size-3 shrink-0" />
                                    <span className="truncate">{monitor.service.name}</span>
                                </Link>
                                <span aria-hidden className="text-subtle">
                                    ·
                                </span>
                            </>
                        )}
                        {/* A URL already says it is checked over HTTP; every other kind needs naming. */}
                        {(monitor.kind !== 'http' || !monitor.target) && (
                            <span className="text-subtle">{t(`monitors.kind.${monitor.kind}`)}</span>
                        )}
                        {monitor.target && <span className="truncate">{monitor.target}</span>}
                    </div>
                    {/* The figure columns are gone on a phone, so the two that matter most follow the target. */}
                    {monitor.last_checked_at && (
                        <p className="mt-0.5 font-mono text-xs text-muted-foreground tabular-nums md:hidden">
                            {uptime} · {formatDuration(monitor.avg_response_ms)}
                        </p>
                    )}
                </div>
            </div>

            <UptimeBar buckets={monitor.buckets} label={t('monitors.bar.label', { uptime })} />

            <span className="text-right font-mono text-sm tabular-nums max-md:hidden">{uptime}</span>
            <span
                key={`response-${checks}`}
                className={cn('text-right font-mono text-sm text-muted-foreground tabular-nums max-md:hidden', ticking)}
            >
                {formatDuration(monitor.avg_response_ms)}
            </span>
            <span
                key={`checked-${checks}`}
                className={cn('text-right text-sm text-muted-foreground max-lg:hidden', ticking)}
            >
                {monitor.last_checked_at ? formatRelative(monitor.last_checked_at) : t('monitors.never')}
            </span>

            <div className="flex justify-end max-md:absolute max-md:top-3 max-md:right-3">
                <MonitorRowActions monitor={monitor} isAdmin={isAdmin} className="row-action" />
            </div>
        </li>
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
function StatusCounts({ monitors, active }: { monitors: MonitorSummary[]; active: Filters }) {
    const order: DisplayStatus[] = ['up', 'degraded', 'down', 'maintenance', 'pending', 'paused'];

    return (
        <ul className="flex flex-wrap items-center gap-x-4 gap-y-1 text-sm text-muted-foreground">
            {order.map((status) => {
                const count = monitors.filter((monitor) => displayStatus(monitor) === status).length;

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

function EmptyState({ isAdmin }: { isAdmin: boolean }) {
    return (
        <div className="mt-6 flex flex-col items-center gap-3 rounded-xl border border-dashed px-6 py-20 text-center">
            <span className="flex size-10 items-center justify-center rounded-full bg-brand-soft text-brand">
                <Activity className="size-5" />
            </span>
            <h2 className="font-medium">{t('monitors.empty.title')}</h2>
            <p className="max-w-sm text-sm text-muted-foreground">{t('monitors.empty.description')}</p>
            {isAdmin && <NewMonitorButton />}
        </div>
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

/** Ticks one monitor or a whole set; a set that is partly picked shows a dash. */
function SelectBox({
    ids,
    selection,
    label,
    className,
}: {
    ids: string[];
    selection: MonitorSelection;
    label: string;
    className?: string;
}) {
    const count = ids.filter(selection.isSelected).length;
    const checked = count === 0 ? false : count === ids.length ? true : 'indeterminate';

    return (
        <Checkbox
            aria-label={label}
            checked={checked}
            disabled={ids.length === 0}
            onCheckedChange={() => selection.toggle(ids, checked !== true)}
            className={className}
        />
    );
}
