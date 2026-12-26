import { Time } from '@/components/time';
import { ChevronRight } from 'lucide-react';
import { Fragment, useState } from 'react';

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

/** A run is one step without the connection around it, so it is drawn as the request of a check is. */
function timed(result: CheckResult): Timed {
    return result.run_ms === null ? result : { ...result, response_time_ms: result.run_ms };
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
    /** Fold a run of failures with the same outcome into one row that opens on a click. */
    collapseRepeats?: boolean;
    /** The results are what a job reported about its runs, not checks from here. */
    isPush?: boolean;
}

/** A run this long or longer folds; two in a row still read fine on their own. */
const MIN_RUN = 3;

/** Consecutive results grouped by failures with the same message, newest first like the list itself. */
export function runsOf(results: CheckResult[]): CheckResult[][] {
    const runs: CheckResult[][] = [];

    for (const result of results) {
        const last = runs.at(-1);
        const previous = last?.at(-1);

        if (last && previous && repeats(previous, result)) {
            last.push(result);
        } else {
            runs.push([result]);
        }
    }

    return runs;
}

function repeats(a: CheckResult, b: CheckResult): boolean {
    return (
        !a.up &&
        !b.up &&
        a.message === b.message &&
        a.status_code === b.status_code &&
        a.response === null &&
        b.response === null
    );
}

export function CheckList({
    results,
    rowClassName,
    isScrolling = false,
    collapseRepeats = false,
    isPush = false,
}: Props) {
    const [opened, setOpened] = useState<Set<string>>(new Set());
    const slowest = Math.max(1, ...results.map((result) => total(timed(result))));
    // The time and the outcome read from the left; the figures line up along the right edge.
    const columns =
        'grid grid-cols-[auto_minmax(0,1fr)_auto] items-center gap-x-4 px-5 sm:grid-cols-[auto_10.5rem_minmax(0,1fr)_5rem_4.5rem]';
    // On a phone the outcome has no room beside the time, so it takes a line of its own below it.
    const outcome = 'max-sm:col-span-2 max-sm:col-start-2 max-sm:row-start-2';
    const figure = 'max-sm:col-start-3 max-sm:row-start-1';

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
                <span className="max-sm:hidden">{t('monitors.show.columns.result')}</span>
                <span className="text-right sm:col-span-2">
                    {t(isPush ? 'monitors.show.columns.runTime' : 'monitors.show.columns.response')}
                </span>
            </div>
            <ul className="divide-y">
                {(collapseRepeats ? runsOf(results) : results.map((result) => [result])).map((run) => {
                    const [newest] = run;
                    const oldest = run[run.length - 1];

                    if (run.length < MIN_RUN || opened.has(oldest.id)) {
                        return <Fragment key={oldest.id}>{run.map(row)}</Fragment>;
                    }

                    return (
                        <li
                            key={oldest.id}
                            className={cn(columns, 'gap-y-1 py-2.5 transition-colors', rowClassName?.(newest))}
                        >
                            <StatusDot status="down" still />
                            <span className="font-mono text-muted-foreground">
                                <time dateTime={newest.checked_at}>{formatDateTime(newest.checked_at)}</time>
                            </span>
                            <span className={cn('flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1', outcome)}>
                                <CheckMessage message={newest.message} statusCode={newest.status_code} up={false} />
                                <button
                                    type="button"
                                    onClick={() => setOpened((current) => new Set(current).add(oldest.id))}
                                    className="inline-flex items-center gap-0.5 rounded-full border px-2 text-xs text-muted-foreground outline-none hover:bg-surface-raised hover:text-foreground focus-visible:ring-[3px] focus-visible:ring-ring/50"
                                >
                                    {t('monitors.show.repeats', {
                                        count: run.length,
                                        time: formatDateTime(oldest.checked_at),
                                    })}
                                    <ChevronRight className="size-3" />
                                </button>
                            </span>
                            <span aria-hidden className="h-1.5 rounded-full bg-border max-sm:hidden" />
                            <span className={cn('text-right font-mono tabular-nums', figure)}>
                                {formatDuration(null)}
                            </span>
                        </li>
                    );
                })}
            </ul>
        </div>
    );

    function row(result: CheckResult) {
        return (
            <li
                key={result.id}
                className={cn(columns, 'gap-y-1 py-2.5 transition-colors sm:gap-y-2', rowClassName?.(result))}
            >
                <StatusDot status={result.up ? (result.degraded ? 'degraded' : 'up') : 'down'} still />
                <Time value={result.checked_at} className="font-mono text-muted-foreground" />
                <CheckMessage
                    message={result.message}
                    statusCode={result.status_code}
                    up={result.up}
                    className={outcome}
                />
                {total(timed(result)) > 0 ? (
                    <PhaseBar result={timed(result)} slowest={slowest} failed={!result.up} className="max-sm:hidden" />
                ) : (
                    <span aria-hidden className="h-1.5 rounded-full bg-border max-sm:hidden" />
                )}
                <span
                    className={cn(
                        'text-right font-mono tabular-nums',
                        figure,
                        result.degraded && 'text-status-degraded',
                    )}
                >
                    {formatDuration(result.run_ms ?? result.response_time_ms)}
                </span>
                {result.response && (
                    <details className="col-span-full min-w-0">
                        <summary className="cursor-pointer text-xs text-muted-foreground hover:text-foreground">
                            {t(result.status_code === null ? 'monitors.show.output' : 'monitors.show.savedResponse')}
                        </summary>
                        <pre className="mt-2 max-h-64 overflow-auto rounded-md border bg-background p-3 font-mono text-xs break-all whitespace-pre-wrap">
                            {result.response}
                        </pre>
                    </details>
                )}
            </li>
        );
    }
}
