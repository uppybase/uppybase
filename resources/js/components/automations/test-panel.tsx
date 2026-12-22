import { FlaskConical, LoaderCircle, X } from 'lucide-react';
import { useState } from 'react';

import { RunStatusBadge, RunTimeline } from '@/components/automations/run-timeline';
import { Segmented } from '@/components/segmented';
import { Button } from '@/components/ui/button';
import { formatRelative } from '@/lib/format';
import { handleLabel, nodeTitle, summarizeNode, triggerOf } from '@/lib/automations';
import { t } from '@/lib/i18n';
import { cn } from '@/lib/utils';
import type { EditorOptions, Graph, NodeDefinition, RunTrace, TriggerType } from '@/types/automations';

export interface TestRequest {
    event_id: string | null;
    event_type: TriggerType;
    decisions: Record<string, string>;
}

interface Props {
    graph: Graph;
    catalog: NodeDefinition[];
    options: EditorOptions;
    trace: RunTrace | null;
    running: boolean;
    /** The step the trace is at while it plays back. */
    active: string | null;
    focused: string | null;
    onRun: (request: TestRequest) => void;
    onFocus: (nodeId: string) => void;
    onExit: () => void;
    onClose: () => void;
}

/** Runs the draft against a real or made-up event. Nothing is sent; the trace shows where it would go. */
export function TestPanel({
    graph,
    catalog,
    options,
    trace,
    running,
    active,
    focused,
    onRun,
    onFocus,
    onExit,
    onClose,
}: Props) {
    const trigger = triggerOf(graph);
    const triggerType = trigger?.type as TriggerType | undefined;
    const samples = options.samples.filter((sample) => sample.type === triggerType);
    const [eventId, setEventId] = useState<string | null>(samples[0]?.id ?? null);
    const waits = graph.nodes.filter((node) => node.type === 'logic.wait_for_resolve');
    const [decisions, setDecisions] = useState<Record<string, string>>({});

    return (
        <aside aria-label={t('automations.test.title')} className="flex h-full min-h-0 flex-col">
            <header className="flex items-start gap-3 border-b p-4">
                <span className="flex size-9 shrink-0 items-center justify-center rounded-lg bg-brand-soft text-brand">
                    <FlaskConical className="size-4.5" />
                </span>
                <div className="min-w-0 flex-1">
                    <h2 className="text-base font-semibold">{t('automations.test.title')}</h2>
                    <p className="mt-0.5 text-sm text-muted-foreground">{t('automations.test.description')}</p>
                </div>
                <Button variant="ghost" size="icon-sm" onClick={onClose} aria-label={t('automations.inspector.close')}>
                    <X />
                </Button>
            </header>

            <div className="min-h-0 flex-1 overflow-y-auto">
                {trace ? (
                    <div className="grid gap-4 p-4">
                        <div className="flex items-center justify-between gap-2">
                            <RunStatusBadge status={trace.run.status} />
                            <Button variant="outline" size="sm" onClick={onExit}>
                                {t('automations.test.again')}
                            </Button>
                        </div>
                        {trace.run.error && <p className="text-sm text-destructive">{trace.run.error}</p>}
                        <RunTimeline trace={trace} graph={graph} focused={focused} active={active} onFocus={onFocus} />
                    </div>
                ) : !trigger ? (
                    <p className="p-4 text-sm text-muted-foreground">{t('automations.test.noTrigger')}</p>
                ) : (
                    <div className="grid gap-6 p-4">
                        <section className="grid gap-2">
                            <h3 className="text-sm font-medium">{t('automations.test.event')}</h3>
                            <div role="radiogroup" aria-label={t('automations.test.event')} className="grid gap-1.5">
                                {samples.map((sample) => (
                                    <EventOption
                                        key={sample.id}
                                        checked={eventId === sample.id}
                                        onSelect={() => setEventId(sample.id)}
                                        title={sample.monitor?.name ?? sample.service?.name ?? nodeTitle(sample.type)}
                                        detail={t('automations.test.realEvent', {
                                            time: formatRelative(sample.occurred_at),
                                        })}
                                    />
                                ))}
                                <EventOption
                                    checked={eventId === null}
                                    onSelect={() => setEventId(null)}
                                    title={t('automations.test.synthetic')}
                                    detail={t('automations.test.syntheticHint', { trigger: nodeTitle(trigger.type) })}
                                />
                            </div>
                        </section>

                        {waits.length > 0 && (
                            <section className="grid gap-3">
                                <div>
                                    <h3 className="text-sm font-medium">{t('automations.test.outcomes')}</h3>
                                    <p className="text-xs text-muted-foreground">
                                        {t('automations.test.outcomesHint')}
                                    </p>
                                </div>
                                {waits.map((node) => {
                                    const handles = catalog.find((d) => d.type === node.type)?.handles ?? [];

                                    return (
                                        <div key={node.id} className="grid gap-1.5">
                                            <span className="truncate text-sm">
                                                {nodeTitle(node.type)}{' '}
                                                <span className="text-muted-foreground">
                                                    · {summarizeNode(node, options)}
                                                </span>
                                            </span>
                                            <Segmented<string>
                                                label={nodeTitle(node.type)}
                                                value={decisions[node.id] ?? handles[0]?.id}
                                                options={handles.map((handle) => ({
                                                    value: handle.id,
                                                    label: handleLabel(handle.id),
                                                }))}
                                                onChange={(handle) =>
                                                    setDecisions((current) => ({ ...current, [node.id]: handle }))
                                                }
                                            />
                                        </div>
                                    );
                                })}
                            </section>
                        )}
                    </div>
                )}
            </div>

            {!trace && trigger && (
                <footer className="border-t p-4">
                    <Button
                        className="w-full"
                        disabled={running}
                        onClick={() =>
                            onRun({
                                event_id: eventId,
                                event_type: trigger.type as TriggerType,
                                decisions: Object.fromEntries(
                                    waits.map((node) => [
                                        node.id,
                                        decisions[node.id] ??
                                            catalog.find((d) => d.type === node.type)?.handles[0]?.id ??
                                            'next',
                                    ]),
                                ),
                            })
                        }
                    >
                        {running ? <LoaderCircle className="animate-spin" /> : <FlaskConical />}
                        {t('automations.test.run')}
                    </Button>
                    <p className="mt-2 text-center text-xs text-muted-foreground">
                        {t('automations.test.nothingSent')}
                    </p>
                </footer>
            )}
        </aside>
    );
}

function EventOption({
    checked,
    onSelect,
    title,
    detail,
}: {
    checked: boolean;
    onSelect: () => void;
    title: string;
    detail: string;
}) {
    return (
        <button
            type="button"
            role="radio"
            aria-checked={checked}
            onClick={onSelect}
            className={cn(
                'flex items-start gap-3 rounded-lg border px-3 py-2 text-left transition-colors outline-none hover:border-border-strong focus-visible:ring-[3px] focus-visible:ring-ring/50',
                checked && 'border-brand bg-brand-soft hover:border-brand',
            )}
        >
            <span
                className={cn(
                    'mt-0.5 flex size-4 shrink-0 items-center justify-center rounded-full border border-input',
                    checked && 'border-brand',
                )}
            >
                {checked && <span className="size-2 rounded-full bg-brand" />}
            </span>
            <span className="grid min-w-0 gap-0.5">
                <span className="truncate text-sm font-medium">{title}</span>
                <span className="text-xs text-muted-foreground">{detail}</span>
            </span>
        </button>
    );
}
