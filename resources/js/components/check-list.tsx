import { CheckMessage } from '@/components/check-message';
import { StatusDot } from '@/components/status-dot';
import { formatDateTime, formatDuration } from '@/lib/format';
import { t } from '@/lib/i18n';
import { cn } from '@/lib/utils';
import type { CheckResult } from '@/types';

/** The steps of an HTTP check in the order they happen, each with the color it has in every chart. */
export const phases = [
    { key: 'dns_ms', label: t('monitors.timing.dns'), color: 'bg-tag-cyan' },
    { key: 'connect_ms', label: t('monitors.timing.connect'), color: 'bg-tag-indigo' },
    { key: 'tls_ms', label: t('monitors.timing.tls'), color: 'bg-tag-pink' },
    { key: 'response_time_ms', label: t('monitors.timing.request'), color: 'bg-brand' },
] as const;

type Timed = Pick<CheckResult, (typeof phases)[number]['key']>;

function total(result: Timed): number {
    return phases.reduce((sum, phase) => sum + (result[phase.key] ?? 0), 0);
}

/** One bar cut into the steps that were measured, as wide as the check was slow next to `slowest`. */
export function PhaseBar({
    result,
    slowest,
    failed = false,
    className,
}: {
    result: Timed;
    slowest: number;
    failed?: boolean;
    className?: string;
}) {
    const measured = phases.filter((phase) => (result[phase.key] ?? 0) > 0);
    const summary = measured.map((phase) => `${phase.label} ${formatDuration(result[phase.key])}`).join(' · ');

    return (
        <span
            title={summary || undefined}
            className={cn('flex h-1.5 overflow-hidden rounded-full bg-border', className)}
        >
            <span className="flex h-full gap-px" style={{ width: `${Math.max(4, (total(result) / slowest) * 100)}%` }}>
                {measured.map((phase) => (
                    <span
                        key={phase.key}
                        className={cn(
                            'h-full first:rounded-l-full last:rounded-r-full',
                            failed ? 'bg-status-down' : phase.color,
                        )}
                        style={{ flexGrow: result[phase.key] ?? 0 }}
                    />
                ))}
            </span>
        </span>
    );
}

interface Props {
    results: CheckResult[];
    rowClassName?: (result: CheckResult) => string;
    /** The list sits in a box that scrolls, so the column names stay in view. */
    isScrolling?: boolean;
}

export function CheckList({ results, rowClassName, isScrolling = false }: Props) {
    const slowest = Math.max(1, ...results.map(total));
    // The time and the outcome read from the left; the figures line up along the right edge.
    const columns =
        'grid grid-cols-[auto_10.5rem_minmax(0,1fr)_4.5rem] items-center gap-x-4 px-5 sm:grid-cols-[auto_10.5rem_minmax(0,1fr)_5rem_4.5rem]';

    return (
        <div className="text-sm">
            <div
                className={cn(
                    columns,
                    'border-b bg-card py-2 text-xs font-medium tracking-wide text-subtle uppercase',
                    isScrolling && 'sticky top-0 z-10',
                )}
            >
                <span aria-hidden className="size-2.5" />
                <span>{t('monitors.show.columns.time')}</span>
                <span>{t('monitors.show.columns.result')}</span>
                <span className="text-right sm:col-span-2">{t('monitors.show.columns.response')}</span>
            </div>
            <ul className="divide-y">
                {results.map((result) => (
                    <li
                        key={result.id}
                        className={cn(columns, 'gap-y-2 py-2.5 transition-colors', rowClassName?.(result))}
                    >
                        <StatusDot status={result.up ? (result.degraded ? 'degraded' : 'up') : 'down'} still />
                        <time dateTime={result.checked_at} className="font-mono text-muted-foreground">
                            {formatDateTime(result.checked_at)}
                        </time>
                        <CheckMessage message={result.message} statusCode={result.status_code} up={result.up} />
                        {total(result) > 0 ? (
                            <PhaseBar result={result} slowest={slowest} failed={!result.up} className="max-sm:hidden" />
                        ) : (
                            <span aria-hidden className="h-1.5 rounded-full bg-border max-sm:hidden" />
                        )}
                        <span
                            className={cn(
                                'text-right font-mono tabular-nums',
                                result.degraded && 'text-status-degraded',
                            )}
                        >
                            {formatDuration(result.response_time_ms)}
                        </span>
                        {result.response && (
                            <details className="col-span-full min-w-0">
                                <summary className="cursor-pointer text-xs text-muted-foreground hover:text-foreground">
                                    {t('monitors.show.savedResponse')}
                                </summary>
                                <pre className="mt-2 max-h-64 overflow-auto rounded-md border bg-background p-3 font-mono text-xs break-all whitespace-pre-wrap">
                                    {result.response}
                                </pre>
                            </details>
                        )}
                    </li>
                ))}
            </ul>
        </div>
    );
}
