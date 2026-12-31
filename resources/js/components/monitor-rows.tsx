import { Link } from '@inertiajs/react';
import { Boxes } from 'lucide-react';
import type { ReactNode } from 'react';

import { EnvironmentLabel } from '@/components/environment-label';
import { ManagedByBadge } from '@/components/managed-by';
import { MonitorRowActions } from '@/components/monitor-actions';
import type { MonitorSelection } from '@/components/monitor-selection';
import { StatusDot, statusLabel, type DisplayStatus } from '@/components/status-dot';
import { TagList } from '@/components/tag-chip';
import { Time } from '@/components/time';
import { Checkbox } from '@/components/ui/checkbox';
import { UptimeBar } from '@/components/uptime-bar';
import { useChangeCount } from '@/hooks/use-change-count';
import { toBuckets } from '@/lib/buckets';
import { formatDuration, formatUptime } from '@/lib/format';
import { t } from '@/lib/i18n';
import { cn } from '@/lib/utils';
import type { Bucket, MonitorListing, Slice } from '@/types';

/** The last day of every listed monitor. */
export interface History {
    starts_at: number;
    bucket_seconds: number;
    monitors: Record<string, { uptime: number | null; avg_response_ms: number | null; buckets: Slice[] }>;
}

/** A monitor as a row shows it: what someone set up, how it stands and how its last day went. */
export interface ListedMonitor extends MonitorListing {
    status: DisplayStatus;
    paused: boolean;
    /** Unix seconds. */
    last_checked_at: number | null;
    uptime: number | null;
    avg_response_ms: number | null;
    /** Built when the row is drawn, since most rows of a long list never are. */
    buckets: () => Bucket[];
}

/** How each monitor stands, and the Unix time of its latest check. */
export type Statuses = Record<string, [status: DisplayStatus, last_checked_at: number | null]>;

/** What a row measures on a wide screen, until it has been drawn. */
export const ROW_HEIGHT = 77;
/** The bars and figures cover a day and names rarely change, so they are asked for less often than the statuses. */
export const SLOW_MS = 60_000;

// The last column holds each row's menu and lines up with the menu of a group heading. A tablet has no room
// for every figure next to a readable name, so the time of the last check waits for a wider screen.
const monitorColumns =
    'grid items-center gap-x-4 md:grid-cols-[minmax(0,2fr)_minmax(0,1fr)_4.5rem_4.5rem_2rem] md:pr-3 lg:gap-x-6 lg:grid-cols-[minmax(0,2fr)_minmax(0,1.5fr)_4.5rem_4.5rem_5.5rem_2rem]';

export function combine(listings: MonitorListing[], statuses: Statuses, history?: History): ListedMonitor[] {
    return listings.map((listing) => {
        const [status, lastCheckedAt] = statuses[listing.id] ?? ['pending', null];
        const day = history?.monitors[listing.id];

        return {
            ...listing,
            status,
            paused: status === 'paused',
            last_checked_at: lastCheckedAt,
            uptime: day?.uptime ?? null,
            avg_response_ms: day?.avg_response_ms ?? null,
            buckets: () => (history && day ? toBuckets(day.buckets, history.starts_at, history.bucket_seconds) : []),
        };
    });
}

/** The names of the columns, which a phone has no room for. */
export function MonitorColumns({ children }: { children?: ReactNode }) {
    return (
        <div
            className={`${monitorColumns} border-b px-5 py-2.5 text-xs font-medium tracking-wide text-subtle uppercase max-md:hidden`}
        >
            <span className="flex items-center gap-3">
                {children}
                {t('monitors.columns.monitor')}
            </span>
            <span>{t('monitors.columns.history')}</span>
            <span className="text-right">{t('monitors.columns.uptime')}</span>
            <span className="text-right">{t('monitors.columns.response')}</span>
            <span className="text-right max-lg:hidden">{t('monitors.columns.lastCheck')}</span>
            <span />
        </div>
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

export function MonitorRow({
    monitor,
    isAdmin,
    selection,
}: {
    monitor: ListedMonitor;
    isAdmin: boolean;
    selection: MonitorSelection | null;
}) {
    const { status } = monitor;
    const uptime = formatUptime(monitor.uptime);
    const statusChanges = useChangeCount(status);
    const checks = useChangeCount(monitor.last_checked_at);
    const ticking = checks > 0 && 'motion-safe:animate-tick';

    return (
        <div
            role="listitem"
            className={cn(
                `${monitorColumns} group/row relative gap-y-3 px-5 py-4 transition-colors duration-200 hover:bg-surface-raised/50 has-[[data-state=open]]:bg-surface-raised/50`,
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
                <div className="min-w-0 flex-1">
                    <div className="flex items-center gap-2">
                        <Link
                            href={`/monitors/${monitor.id}`}
                            style={{ viewTransitionName: `monitor-${monitor.id}` }}
                            title={monitor.name}
                            // The end of a name is where names differ, so a long one takes a second line.
                            className="line-clamp-2 max-w-full shrink-0 rounded-sm font-medium wrap-break-word outline-none hover:underline focus-visible:ring-[3px] focus-visible:ring-ring/50"
                        >
                            {monitor.name}
                        </Link>
                        <span className="sr-only">{statusLabel(status)}</span>
                        {/* Tags take what room is left. One that does not fit wraps out of sight instead of being cut. */}
                        <TagList
                            tags={monitor.tags}
                            className="h-5 min-w-0 flex-1 overflow-hidden before:h-5 before:content-['']"
                        />
                    </div>
                    {/* The labels go with the address, so a name has the width to itself. */}
                    <div className="mt-0.5 flex items-center gap-1.5 font-mono text-xs text-muted-foreground">
                        {monitor.environment && (
                            <EnvironmentLabel
                                name={monitor.environment.name}
                                color={monitor.environment.color}
                                isShort
                                className="max-w-24 shrink-0"
                            />
                        )}
                        <ManagedByBadge managedBy={monitor.managed_by} iconOnly />
                        {status === 'paused' && (
                            <span className="shrink-0 rounded-full border px-1.5 font-sans text-[11px] text-muted-foreground">
                                {t('monitors.status.paused')}
                            </span>
                        )}
                        {status === 'maintenance' && (
                            <span className="shrink-0 rounded-full border border-status-maintenance/40 px-1.5 font-sans text-[11px] text-status-maintenance">
                                {t('maintenance.status')}
                            </span>
                        )}
                        {monitor.service && monitor.service.name !== monitor.group?.name && (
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

            <UptimeBar buckets={monitor.buckets()} label={t('monitors.bar.label', { uptime })} />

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
                {monitor.last_checked_at ? (
                    <Time value={new Date(monitor.last_checked_at * 1000).toISOString()} format="relative" />
                ) : (
                    t('monitors.never')
                )}
            </span>

            <div className="flex justify-end max-md:absolute max-md:top-3 max-md:right-3">
                <MonitorRowActions monitor={monitor} isAdmin={isAdmin} className="row-action" />
            </div>
        </div>
    );
}

/** Ticks one monitor or a whole set; a set that is partly picked shows a dash. */
export function SelectBox({
    ids,
    selection,
    label,
    isEverything = false,
    className,
}: {
    ids: string[];
    selection: MonitorSelection;
    label: string;
    /** `ids` is all that the filters show. */
    isEverything?: boolean;
    className?: string;
}) {
    const count = ids.filter(selection.isSelected).length;
    const checked = count === 0 ? false : count === ids.length ? true : 'indeterminate';

    return (
        <Checkbox
            aria-label={label}
            checked={checked}
            disabled={ids.length === 0}
            onCheckedChange={() =>
                isEverything && checked !== true ? selection.selectAll() : selection.toggle(ids, checked !== true)
            }
            className={className}
        />
    );
}
