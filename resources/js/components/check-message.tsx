import { cn } from '@/lib/utils';

/** An HTTP check reports `200 OK`, or `Unexpected status 503 Service Unavailable` when the status was not accepted. */
const withStatus = /^(?:(Unexpected status) )?([1-5]\d{2})(?: (.*))?$/;

const badgeColors: Record<string, string> = {
    '2': 'bg-status-up/15 text-status-up',
    '3': 'bg-tag-blue/15 text-tag-blue',
    '4': 'bg-status-degraded/15 text-status-degraded',
    '5': 'bg-status-down/15 text-status-down',
};

/** What a check reported. An HTTP status code stands out as a badge, colored by its class. */
export function CheckMessage({
    message,
    statusCode = null,
    up,
    className,
}: {
    message: string | null;
    /** The status as the check stored it; older checks only carry it inside the message. */
    statusCode?: number | null;
    up: boolean;
    className?: string;
}) {
    const [, prefix, parsed, reason] = message?.match(withStatus) ?? [];
    const code = parsed ?? statusCode?.toString();
    // A failure about something else, such as a missing keyword, keeps its own words next to the status.
    const words = parsed ? [prefix, reason].filter(Boolean).join(': ') : message;
    const text = cn('truncate text-muted-foreground', !up && 'text-status-down');

    if (!code) {
        return <span className={cn(text, className)}>{message}</span>;
    }

    return (
        <span className={cn('flex min-w-0 items-center gap-2', className)}>
            <span
                className={cn(
                    'shrink-0 rounded-sm px-1.5 py-0.5 font-mono text-xs leading-none font-medium tabular-nums',
                    badgeColors[code[0]] ?? 'bg-surface-raised text-muted-foreground',
                )}
            >
                {code}
            </span>
            <span className={text}>{words}</span>
        </span>
    );
}
