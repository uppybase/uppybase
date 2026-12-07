import { useState } from 'react';
import type { PointerEvent } from 'react';

import { niceCeiling } from '@/components/response-chart';
import { useElementWidth } from '@/hooks/use-element-width';
import { formatAxisTime, formatDateTime, formatDuration } from '@/lib/format';
import { t } from '@/lib/i18n';
import type { CheckResult } from '@/types';

interface Props {
    /** The checks around the incident, newest first. */
    results: CheckResult[];
    startedAt: string;
    resolvedAt: string | null;
    label: string;
}

const height = 140;
const top = 12;
const bottom = 24;
const plot = height - top - bottom;
const inset = 6;

/** How fast the monitor answered before, during and after an incident, with the outage shaded behind it. */
export function IncidentChart({ results, startedAt, resolvedAt, label }: Props) {
    const [ref, width] = useElementWidth<HTMLDivElement>();
    const [hovered, setHovered] = useState<number | null>(null);

    const points = results.toReversed().map((result) => ({ result, time: new Date(result.checked_at).getTime() }));
    const started = new Date(startedAt).getTime();
    const ended = resolvedAt ? new Date(resolvedAt).getTime() : null;
    const from = Math.min(started, ...points.map((point) => point.time));
    const to = Math.max(ended ?? started, ...points.map((point) => point.time));
    const span = Math.max(1, to - from);
    const ceiling = niceCeiling(Math.max(0, ...points.map((point) => point.result.response_time_ms ?? 0)));

    const x = (time: number) => inset + ((time - from) / span) * (width - inset * 2);
    const y = (value: number) => top + (1 - value / ceiling) * plot;
    const active = hovered === null ? null : points[hovered];

    function nearest(event: PointerEvent<SVGSVGElement>) {
        const position = event.clientX - event.currentTarget.getBoundingClientRect().left;
        let closest = 0;

        points.forEach((point, index) => {
            if (Math.abs(x(point.time) - position) < Math.abs(x(points[closest].time) - position)) {
                closest = index;
            }
        });

        setHovered(closest);
    }

    return (
        <div ref={ref} className="relative" style={{ height }}>
            {width > 0 && (
                <svg
                    width={width}
                    height={height}
                    role="img"
                    aria-label={label}
                    className="block touch-pan-y"
                    onPointerMove={nearest}
                    onPointerLeave={() => setHovered(null)}
                >
                    <rect
                        x={x(started)}
                        y={top}
                        width={Math.max(2, (ended === null ? width : x(ended)) - x(started))}
                        height={plot}
                        fill="var(--status-down)"
                        opacity={0.14}
                    />

                    {[1, 0.5, 0].map((fraction) => (
                        <line
                            key={fraction}
                            x1={0}
                            x2={width}
                            y1={y(ceiling * fraction)}
                            y2={y(ceiling * fraction)}
                            stroke="var(--border)"
                            strokeDasharray={fraction === 0 ? undefined : '3 4'}
                        />
                    ))}

                    {timedRuns(points.map((point) => point.result)).map((run) =>
                        run.length === 1 ? (
                            <circle
                                key={run[0]}
                                cx={x(points[run[0]].time)}
                                cy={y(points[run[0]].result.response_time_ms ?? 0)}
                                r={2}
                                fill="var(--brand)"
                            />
                        ) : (
                            <path
                                key={run[0]}
                                d={run
                                    .map(
                                        (index, position) =>
                                            `${position === 0 ? 'M' : 'L'}${x(points[index].time)} ${y(points[index].result.response_time_ms ?? 0)}`,
                                    )
                                    .join('')}
                                fill="none"
                                stroke="var(--brand)"
                                strokeWidth={1.75}
                                strokeLinejoin="round"
                                strokeLinecap="round"
                            />
                        ),
                    )}

                    {points.map(
                        (point) =>
                            !point.result.up && (
                                <line
                                    key={point.result.id}
                                    x1={x(point.time)}
                                    x2={x(point.time)}
                                    y1={top + plot - 8}
                                    y2={top + plot}
                                    stroke="var(--status-down)"
                                    strokeWidth={2}
                                    strokeLinecap="round"
                                />
                            ),
                    )}

                    {[1, 0.5].map((fraction) => (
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

                    {[0, 0.5, 1].map((fraction) => (
                        <text
                            key={fraction}
                            x={fraction * width}
                            y={height - 6}
                            textAnchor={fraction === 0 ? 'start' : fraction === 1 ? 'end' : 'middle'}
                            fill="var(--text-subtle)"
                            className="font-mono text-[10px]"
                        >
                            {formatAxisTime((from + span * fraction) / 1000, span / 1000 > 86400 ? 86400 : 60)}
                        </text>
                    ))}

                    {active && (
                        <g pointerEvents="none">
                            <line
                                x1={x(active.time)}
                                x2={x(active.time)}
                                y1={top}
                                y2={top + plot}
                                stroke="var(--border-strong)"
                            />
                            {active.result.response_time_ms !== null && active.result.up && (
                                <circle
                                    cx={x(active.time)}
                                    cy={y(active.result.response_time_ms)}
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

            {active && (
                <p
                    className="pointer-events-none absolute top-0 z-10 -translate-x-1/2 rounded-md border bg-popover px-2 py-1 font-mono text-xs whitespace-nowrap shadow-sm"
                    style={{ left: `clamp(5.5rem, ${x(active.time)}px, calc(100% - 5.5rem))` }}
                >
                    <span className="text-muted-foreground">{formatDateTime(active.result.checked_at)}</span>{' '}
                    <span className={active.result.up ? undefined : 'text-status-down'}>
                        {active.result.up
                            ? formatDuration(active.result.response_time_ms)
                            : t('incidents.show.chart.failed')}
                    </span>
                </p>
            )}
        </div>
    );
}

/** Groups neighbouring checks that passed with a timing, so the outage stays a gap in the line. */
function timedRuns(results: CheckResult[]): number[][] {
    const runs: number[][] = [];

    results.forEach((result, index) => {
        if (!result.up || result.response_time_ms === null) {
            return;
        }

        const last = runs.at(-1);

        if (last && last.at(-1) === index - 1) {
            last.push(index);
        } else {
            runs.push([index]);
        }
    });

    return runs;
}
