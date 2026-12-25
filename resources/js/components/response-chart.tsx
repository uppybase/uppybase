import type { MouseEvent, PointerEvent } from 'react';

import { BucketSummary, bucketLength } from '@/components/bucket-summary';
import { useElementWidth } from '@/hooks/use-element-width';
import { formatAxisTime, formatDuration } from '@/lib/format';
import { t } from '@/lib/i18n';
import { cn } from '@/lib/utils';
import type { Bucket } from '@/types';

interface Props {
    buckets: Bucket[];
    label: string;
    hovered: number | null;
    onHover: (index: number | null) => void;
    /** The first and last bucket pinned by clicking; they stay marked while the pointer is elsewhere. */
    selected?: [number, number] | null;
    onSelect?: (index: number) => void;
    /** Responses slower than this many milliseconds count as slow; drawn as a line when it fits the scale. */
    threshold?: number | null;
    /** Draws the line on across buckets without timings, for a job that runs far less often than there are buckets. */
    connected?: boolean;
    /** What to say when there is nothing to draw. */
    empty?: string;
}

const height = 240;
const top = 16;
const bottom = 28;
const plot = height - top - bottom;

export function ResponseChart({
    buckets,
    label,
    hovered,
    onHover,
    selected = null,
    onSelect,
    threshold = null,
    connected = false,
    empty = t('monitors.show.noTimings'),
}: Props) {
    const [ref, width] = useElementWidth<HTMLDivElement>();
    const length = bucketLength(buckets);
    const step = buckets.length > 0 ? width / buckets.length : 0;
    const ceiling = niceCeiling(Math.max(0, ...buckets.map((bucket) => bucket.max_response_ms ?? 0)));

    const x = (index: number) => (index + 0.5) * step;
    const y = (value: number) => top + (1 - value / ceiling) * plot;

    const runs = timedRuns(buckets, connected);
    const hasTimings = runs.length > 0;
    const active = hovered === null ? null : buckets[hovered];

    function bucketAt(event: PointerEvent<SVGSVGElement> | MouseEvent<SVGSVGElement>) {
        const bounds = event.currentTarget.getBoundingClientRect();
        const index = Math.floor(((event.clientX - bounds.left) / bounds.width) * buckets.length);

        return Math.min(buckets.length - 1, Math.max(0, index));
    }

    return (
        <div ref={ref} className="relative" style={{ height }}>
            {width > 0 && (
                <svg
                    width={width}
                    height={height}
                    role="img"
                    aria-label={label}
                    className={cn('block touch-none', onSelect && 'cursor-pointer')}
                    onPointerMove={(event) => onHover(bucketAt(event))}
                    onPointerLeave={() => onHover(null)}
                    onClick={(event) => onSelect?.(bucketAt(event))}
                >
                    {selected !== null && (
                        <rect
                            x={selected[0] * step}
                            y={top}
                            width={(selected[1] - selected[0] + 1) * step}
                            height={plot}
                            fill="var(--brand)"
                            opacity={0.16}
                            className="transition-[x,width] duration-200 motion-reduce:transition-none"
                        />
                    )}

                    {buckets.map(
                        (bucket, index) =>
                            bucket.failures > 0 && (
                                <rect
                                    key={bucket.starts_at}
                                    x={index * step}
                                    y={top}
                                    width={step}
                                    height={plot}
                                    fill="var(--status-down)"
                                    opacity={bucket.failures === bucket.checks ? 0.22 : 0.1}
                                />
                            ),
                    )}

                    {[1, 0.5, 0].map((fraction) => (
                        <g key={fraction}>
                            <line
                                x1={0}
                                x2={width}
                                y1={y(ceiling * fraction)}
                                y2={y(ceiling * fraction)}
                                stroke="var(--border)"
                                strokeDasharray={fraction === 0 ? undefined : '3 4'}
                            />
                        </g>
                    ))}

                    {runs.map((run) => (
                        <g key={run[0]}>
                            <path d={band(run, buckets, x, y)} fill="var(--brand)" opacity={0.14} />
                            {run.length === 1 ? (
                                <circle cx={x(run[0])} cy={y(average(buckets[run[0]]))} r={2} fill="var(--brand)" />
                            ) : (
                                <path
                                    d={line(run, buckets, x, y)}
                                    fill="none"
                                    stroke="var(--brand)"
                                    strokeWidth={1.75}
                                    strokeLinejoin="round"
                                    strokeLinecap="round"
                                />
                            )}
                        </g>
                    ))}

                    {hasTimings && threshold !== null && threshold <= ceiling && (
                        <g pointerEvents="none">
                            <line
                                x1={0}
                                x2={width}
                                y1={y(threshold)}
                                y2={y(threshold)}
                                stroke="var(--status-degraded)"
                                strokeDasharray="6 4"
                                opacity={0.8}
                            />
                            <text
                                x={width - 4}
                                y={y(threshold) - 5}
                                textAnchor="end"
                                fill="var(--status-degraded)"
                                stroke="var(--surface)"
                                strokeWidth={4}
                                paintOrder="stroke"
                                className="font-mono text-[10px]"
                            >
                                {t('monitors.timing.threshold', { duration: formatDuration(threshold) })}
                            </text>
                        </g>
                    )}

                    {hasTimings &&
                        [1, 0.5].map((fraction) => (
                            <text
                                key={fraction}
                                x={4}
                                y={y(ceiling * fraction) - 5}
                                fill="var(--text-subtle)"
                                stroke="var(--surface)"
                                strokeWidth={4}
                                paintOrder="stroke"
                                className="font-mono text-[10px]"
                            >
                                {formatDuration(ceiling * fraction)}
                            </text>
                        ))}

                    {ticks(buckets.length).map((index) => (
                        <text
                            key={index}
                            x={x(index)}
                            y={height - 8}
                            textAnchor="middle"
                            fill="var(--text-subtle)"
                            className="font-mono text-[10px]"
                        >
                            {formatAxisTime(buckets[index].starts_at, length)}
                        </text>
                    ))}

                    {selected !== null &&
                        [selected[0] * step, (selected[1] + 1) * step].map((edge) => (
                            <line
                                key={edge}
                                x1={edge}
                                x2={edge}
                                y1={top}
                                y2={top + plot}
                                stroke="var(--brand)"
                                strokeWidth={1.5}
                                pointerEvents="none"
                            />
                        ))}

                    {hovered !== null && active && (
                        <g pointerEvents="none">
                            <line
                                x1={x(hovered)}
                                x2={x(hovered)}
                                y1={top}
                                y2={top + plot}
                                stroke="var(--border-strong)"
                            />
                            {active.avg_response_ms !== null && (
                                <circle
                                    cx={x(hovered)}
                                    cy={y(active.avg_response_ms)}
                                    r={4}
                                    fill="var(--brand)"
                                    stroke="var(--surface)"
                                    strokeWidth={2}
                                />
                            )}
                        </g>
                    )}
                </svg>
            )}

            {!hasTimings && (
                <p className="pointer-events-none absolute inset-0 flex items-center justify-center px-6 text-center text-sm text-muted-foreground">
                    {empty}
                </p>
            )}

            {hovered !== null && active && (
                <BucketSummary
                    bucket={active}
                    lengthSeconds={length}
                    position={(hovered + 0.5) / buckets.length}
                    detailed
                    className="top-0"
                />
            )}
        </div>
    );
}

/** Groups neighbouring buckets that have timings, so gaps in the data stay gaps in the line unless it is connected. */
function timedRuns(buckets: Bucket[], connected: boolean): number[][] {
    const runs: number[][] = [];

    buckets.forEach((bucket, index) => {
        if (bucket.avg_response_ms === null) {
            return;
        }

        const last = runs.at(-1);

        if (last && (connected || last.at(-1) === index - 1)) {
            last.push(index);
        } else {
            runs.push([index]);
        }
    });

    return runs;
}

type Scale = (value: number) => number;

function average(bucket: Bucket): number {
    return bucket.avg_response_ms ?? 0;
}

function line(run: number[], buckets: Bucket[], x: Scale, y: Scale): string {
    return run
        .map((index, position) => `${position === 0 ? 'M' : 'L'}${x(index)} ${y(average(buckets[index]))}`)
        .join('');
}

function band(run: number[], buckets: Bucket[], x: Scale, y: Scale): string {
    const upper = run.map((index) => `${x(index)} ${y(buckets[index].max_response_ms ?? average(buckets[index]))}`);
    const lower = run
        .toReversed()
        .map((index) => `${x(index)} ${y(buckets[index].min_response_ms ?? average(buckets[index]))}`);

    return `M${[...upper, ...lower].join('L')}Z`;
}

function ticks(count: number): number[] {
    if (count === 0) {
        return [];
    }

    return [0.1, 0.3, 0.5, 0.7, 0.9].map((fraction) => Math.floor(fraction * count));
}

export function niceCeiling(value: number): number {
    if (value <= 0) {
        return 100;
    }

    const magnitude = 10 ** Math.floor(Math.log10(value));
    const step = [1, 2, 2.5, 5, 10].find((candidate) => candidate * magnitude >= value) ?? 10;

    return step * magnitude;
}
