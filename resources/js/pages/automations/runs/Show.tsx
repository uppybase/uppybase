import { Head, Link } from '@inertiajs/react';
import { Panel, ReactFlowProvider, useReactFlow } from '@xyflow/react';
import { Maximize } from 'lucide-react';
import { useState, type ReactNode } from 'react';

import { EditorTopBar } from '@/components/automations/editor-top-bar';
import { FlowCanvas } from '@/components/automations/flow-canvas';
import { RunStatusBadge, RunTimeline } from '@/components/automations/run-timeline';
import { ThemeToggle } from '@/components/theme-toggle';
import { Button } from '@/components/ui/button';
import { EditorLayout } from '@/layouts/editor-layout';
import { nodeTitle, reasonText } from '@/lib/automations';
import { formatDateTime, formatSpan } from '@/lib/format';
import { t } from '@/lib/i18n';
import type { RunShowProps } from '@/types/automations';

export default function Show(props: RunShowProps) {
    return (
        <ReactFlowProvider>
            <RunView {...props} />
        </ReactFlowProvider>
    );
}

Show.layout = (page: ReactNode) => <EditorLayout>{page}</EditorLayout>;

function RunView({ automation, version, trace, catalog, options }: RunShowProps) {
    const flow = useReactFlow();
    const [focused, setFocused] = useState<string | null>(null);
    const { run } = trace;

    function focus(id: string) {
        const node = version.graph.nodes.find((candidate) => candidate.id === id);

        setFocused(id);

        if (node) {
            void flow.setCenter(node.position.x + 124, node.position.y + 42, {
                zoom: Math.max(flow.getZoom(), 0.9),
                duration: 400,
            });
        }
    }

    return (
        <>
            <Head title={t('automations.runs.showTitle', { name: automation.name })} />

            <EditorTopBar>
                <Link
                    href={`/automations/${automation.id}/runs`}
                    className="truncate px-2 text-[15px] font-semibold hover:underline"
                >
                    {automation.name}
                </Link>
                <RunStatusBadge status={run.status} />
                <span className="font-mono text-xs text-muted-foreground">v{version.number}</span>
                {run.mode === 'test' && (
                    <span className="rounded-full border border-dashed px-1.5 text-[11px] text-muted-foreground">
                        {t('automations.runs.test')}
                    </span>
                )}
                <div className="ml-auto flex items-center gap-1">
                    <ThemeToggle />
                    <Button asChild size="sm" variant="outline">
                        <Link href={`/automations/${automation.id}/edit`}>{t('automations.runs.openEditor')}</Link>
                    </Button>
                </div>
            </EditorTopBar>

            <div className="flex min-h-0 flex-1">
                <main className="relative min-w-0 flex-1">
                    <FlowCanvas
                        graph={version.graph}
                        catalog={catalog}
                        options={options}
                        trace={trace}
                        focused={focused}
                        onNodeClick={focus}
                    >
                        <Panel position="bottom-left" className="!m-3">
                            <Button
                                variant="outline"
                                size="icon-sm"
                                className="bg-card"
                                aria-label={t('automations.canvas.fit')}
                                onClick={() => void flow.fitView({ padding: '10%', maxZoom: 1, duration: 300 })}
                            >
                                <Maximize />
                            </Button>
                        </Panel>
                    </FlowCanvas>
                </main>

                <aside className="flex w-[22rem] shrink-0 flex-col border-l bg-card max-md:hidden xl:w-96">
                    <dl className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-2 border-b p-4 text-sm">
                        <dt className="text-muted-foreground">{t('automations.runs.columns.event')}</dt>
                        <dd>{nodeTitle(run.event_type)}</dd>
                        <dt className="text-muted-foreground">
                            {t(run.service ? 'automations.runs.service' : 'automations.runs.columns.monitor')}
                        </dt>
                        <dd>
                            {run.monitor ? (
                                <Link href={`/monitors/${run.monitor.id}`} className="hover:underline">
                                    {run.monitor.name}
                                </Link>
                            ) : run.service ? (
                                <Link href={`/services/${run.service.id}`} className="hover:underline">
                                    {run.service.name}
                                </Link>
                            ) : (
                                '–'
                            )}
                        </dd>
                        <dt className="text-muted-foreground">{t('automations.runs.columns.started')}</dt>
                        <dd className="font-mono text-xs leading-5">{formatDateTime(run.started_at)}</dd>
                        <dt className="text-muted-foreground">{t('automations.runs.columns.duration')}</dt>
                        <dd className="font-mono text-xs leading-5">
                            {run.finished_at
                                ? formatSpan(run.started_at, run.finished_at)
                                : t('automations.runs.ongoing')}
                        </dd>
                        {run.incident_id && (
                            <>
                                <dt className="text-muted-foreground">{t('automations.runs.incident')}</dt>
                                <dd>
                                    <Link href={`/incidents/${run.incident_id}`} className="text-brand hover:underline">
                                        {t('automations.runs.viewIncident')}
                                    </Link>
                                </dd>
                            </>
                        )}
                        {run.reason && (
                            <>
                                <dt className="text-muted-foreground">{t('automations.runs.columns.note')}</dt>
                                <dd>{reasonText(run.reason)}</dd>
                            </>
                        )}
                    </dl>
                    {run.error && (
                        <p className="border-b bg-destructive/5 px-4 py-3 text-sm text-destructive">{run.error}</p>
                    )}
                    <div className="min-h-0 flex-1 overflow-y-auto p-4">
                        <h2 className="mb-3 text-xs font-medium tracking-wide text-subtle uppercase">
                            {t('automations.runs.steps')}
                        </h2>
                        <RunTimeline trace={trace} graph={version.graph} focused={focused} onFocus={focus} />
                    </div>
                </aside>
            </div>
        </>
    );
}
