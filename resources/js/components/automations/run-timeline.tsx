import { Ban, CircleCheck, CircleDashed, CircleX, Clock, Hand, LoaderCircle, Send } from 'lucide-react';

import { categoryStyles, nodeIcons, stepStyles } from '@/components/automations/node-meta';
import { categoryOf, describeOutput, handleLabel, heldText, nodeTitle } from '@/lib/automations';
import { formatDateTime, formatSpan } from '@/lib/format';
import { t } from '@/lib/i18n';
import { cn } from '@/lib/utils';
import type {
    DeliveryStatus,
    Graph,
    RunStatus,
    RunStep,
    RunTrace,
    StepDelivery,
    StepStatus,
} from '@/types/automations';

const stepIcons: Record<StepStatus, typeof CircleCheck> = {
    succeeded: CircleCheck,
    waiting: Clock,
    failed: CircleX,
    skipped: CircleDashed,
};

export const runStyles: Record<RunStatus, { icon: typeof CircleCheck; className: string }> = {
    completed: { icon: CircleCheck, className: 'bg-status-up/15 text-status-up' },
    running: { icon: LoaderCircle, className: 'bg-brand-soft text-brand' },
    waiting: { icon: Clock, className: 'bg-status-degraded/15 text-status-degraded' },
    failed: { icon: CircleX, className: 'bg-destructive/15 text-destructive' },
    cancelled: { icon: Ban, className: 'bg-surface-raised text-muted-foreground' },
};

export function RunStatusBadge({ status, className }: { status: RunStatus; className?: string }) {
    const { icon: Icon, className: tone } = runStyles[status];

    return (
        <span
            className={cn(
                'inline-flex h-6 items-center gap-1.5 rounded-full px-2 text-xs font-medium',
                tone,
                className,
            )}
        >
            <Icon className={cn('size-3.5', status === 'running' && 'animate-spin motion-reduce:animate-none')} />
            {t(`automations.runs.status.${status}`)}
        </span>
    );
}

const deliveryStyles: Record<DeliveryStatus, { icon: typeof CircleCheck; className: string }> = {
    queued: { icon: Send, className: 'text-muted-foreground' },
    sent: { icon: CircleCheck, className: 'text-status-up' },
    failed: { icon: CircleX, className: 'text-destructive' },
    held: { icon: Hand, className: 'text-status-degraded' },
};

/**
 * The alerts of a step that are not simply delivered: still on their way, failed, or passed to a
 * backup channel. "Sent to" covers the rest.
 */
function DeliveryLines({ deliveries }: { deliveries: StepDelivery[] }) {
    const shown = deliveries.filter((delivery) => delivery.status !== 'sent' || delivery.backup_for);

    if (shown.length === 0) {
        return null;
    }

    return (
        <ul aria-label={t('automations.runs.deliveries')} className="grid gap-0.5">
            {shown.map((delivery) => {
                const { icon: Icon, className } = deliveryStyles[delivery.status];

                return (
                    <li
                        key={`${delivery.channel}-${delivery.backup_for ?? ''}`}
                        className="flex min-w-0 items-start gap-1.5 text-xs"
                    >
                        <Icon className={cn('mt-0.5 size-3 shrink-0', className)} />
                        <span className="min-w-0">
                            {delivery.backup_for && (
                                <span className="mr-1 text-muted-foreground">{t('automations.runs.viaBackup')}</span>
                            )}
                            <span className="font-medium">{delivery.channel}</span>
                            <span className={cn('ml-1.5', className)}>
                                {t(`automations.runs.delivery.${delivery.status}`)}
                            </span>
                            {delivery.backup_for && (
                                <span className="ml-1.5 text-muted-foreground">
                                    {t('automations.runs.insteadOf', { channel: delivery.backup_for })}
                                </span>
                            )}
                            {delivery.error && (
                                <span className="block break-words text-muted-foreground">{delivery.error}</span>
                            )}
                        </span>
                    </li>
                );
            })}
        </ul>
    );
}

/** The steps a run took, in order, each with what it did. */
export function RunTimeline({
    trace,
    graph,
    focused,
    active = null,
    onFocus,
}: {
    trace: RunTrace;
    graph: Graph;
    focused?: string | null;
    /** The step a trace that is playing back is at: it shows as running, without its result. */
    active?: string | null;
    onFocus?: (nodeId: string) => void;
}) {
    return (
        <ol className="relative grid gap-0">
            {trace.steps.map((step, index) => {
                const node = graph.nodes.find((candidate) => candidate.id === step.node_id);
                const Icon = node ? nodeIcons[node.type] : CircleDashed;
                const StatusIcon = stepIcons[step.status];
                const isLast = index === trace.steps.length - 1;
                const isActive = active === step.node_id && isLast;
                const held = isActive ? null : heldText(step.output);

                return (
                    <li
                        key={`${step.node_id}-${index}`}
                        ref={isActive ? (item) => item?.scrollIntoView({ block: 'nearest' }) : undefined}
                        className={cn(
                            'relative flex gap-3 pb-4',
                            active && 'animate-in duration-300 fade-in slide-in-from-top-1',
                        )}
                    >
                        {!isLast && <span aria-hidden className="absolute top-8 bottom-0 left-[15px] w-px bg-border" />}
                        <span
                            className={cn(
                                'relative z-[1] flex size-8 shrink-0 items-center justify-center rounded-lg',
                                node ? categoryStyles[categoryOf(node.type)].tile : 'bg-surface-raised',
                            )}
                        >
                            <Icon className="size-4" />
                        </span>
                        <button
                            type="button"
                            onClick={() => onFocus?.(step.node_id)}
                            disabled={!onFocus}
                            aria-current={focused === step.node_id || undefined}
                            className={cn(
                                'grid min-w-0 flex-1 gap-1 rounded-lg px-2 py-1 text-left outline-none enabled:hover:bg-accent focus-visible:ring-[3px] focus-visible:ring-ring/50',
                                focused === step.node_id && 'bg-brand-soft enabled:hover:bg-brand-soft',
                            )}
                        >
                            <span className="flex items-center gap-2">
                                <span className="truncate text-sm font-medium">
                                    {node ? nodeTitle(node.type) : t('automations.runs.removedStep')}
                                </span>
                                {isActive ? (
                                    <span className="ml-auto inline-flex h-5 shrink-0 items-center gap-1 rounded-full bg-brand-soft px-1.5 text-[11px] font-medium text-brand">
                                        <LoaderCircle className="size-3 animate-spin" />
                                        {t('automations.runs.status.running')}
                                    </span>
                                ) : (
                                    <span
                                        className={cn(
                                            'ml-auto inline-flex h-5 shrink-0 items-center gap-1 rounded-full px-1.5 text-[11px] font-medium',
                                            stepStyles[step.status],
                                        )}
                                    >
                                        <StatusIcon className="size-3" />
                                        {t(`automations.steps.${step.status}`)}
                                    </span>
                                )}
                            </span>
                            {!isActive && <StepResult step={step} held={held} />}
                        </button>
                    </li>
                );
            })}
        </ol>
    );
}

function StepResult({ step, held }: { step: RunStep; held: string | null }) {
    return (
        <>
            {step.handle && step.handle !== 'next' && (
                <span className="text-xs text-muted-foreground">
                    {t('automations.runs.leftBy', { handle: handleLabel(step.handle) })}
                </span>
            )}
            {describeOutput(step.output).map((line) => (
                <span key={line} className="text-xs text-muted-foreground">
                    {line}
                </span>
            ))}
            <DeliveryLines deliveries={step.deliveries} />
            {held && (
                <span className="flex items-start gap-1.5 rounded-md bg-status-degraded/12 px-2 py-1 text-xs font-medium text-status-degraded">
                    <Hand className="mt-0.5 size-3 shrink-0" />
                    {held}
                </span>
            )}
            {step.error && <span className="text-xs text-destructive">{step.error}</span>}
            <span className="font-mono text-[11px] text-subtle">
                {formatDateTime(step.started_at)}
                {step.finished_at && step.finished_at !== step.started_at
                    ? ` · ${formatSpan(step.started_at, step.finished_at)}`
                    : ''}
            </span>
        </>
    );
}
