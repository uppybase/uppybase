import { Head, Link, router } from '@inertiajs/react';
import { BellOff, ListChecks, Pencil, Plus, Workflow, Zap } from 'lucide-react';
import { useState, type ReactNode } from 'react';

import { ArchiveDialog } from '@/components/automations/editor-top-bar';
import { categoryStyles, nodeIcons } from '@/components/automations/node-meta';
import { RunStatusBadge } from '@/components/automations/run-timeline';
import { RowActions } from '@/components/row-actions';
import { AlertingTabs } from '@/components/alerting-tabs';
import { Button } from '@/components/ui/button';
import { DropdownMenuItem, DropdownMenuSeparator } from '@/components/ui/dropdown-menu';
import { Switch } from '@/components/ui/switch';
import { WithTooltip } from '@/components/ui/tooltip';
import { AppLayout } from '@/layouts/app-layout';
import { describeScope, nodeTitle, plural } from '@/lib/automations';
import { formatCount, formatRelative } from '@/lib/format';
import { t } from '@/lib/i18n';
import { cn } from '@/lib/utils';
import type { AutomationSummary, IndexProps, MonitorRef } from '@/types/automations';

const columns = 'grid items-center gap-x-6 md:grid-cols-[minmax(0,1fr)_8.5rem_9rem_4.5rem_2.75rem_2rem]';

export default function Index({ automations, silent_monitors }: IndexProps) {
    return (
        <>
            <Head title={t('automations.title')} />
            <AlertingTabs />

            <div className="flex flex-wrap items-start justify-between gap-4">
                <div>
                    <h1 className="text-2xl font-semibold tracking-tight">{t('automations.title')}</h1>
                    <p className="mt-1 text-sm text-muted-foreground">{t('automations.description')}</p>
                </div>
                <div className="flex items-center gap-2">
                    <Button asChild size="sm" variant="outline">
                        <Link href="/automations/rules/create">
                            <Zap /> {t('automations.newRule')}
                        </Link>
                    </Button>
                    <Button asChild size="sm">
                        <Link href="/automations/create">
                            <Plus /> {t('automations.new')}
                        </Link>
                    </Button>
                </div>
            </div>

            {silent_monitors.length > 0 && <SilentMonitors monitors={silent_monitors} />}

            {automations.length === 0 ? (
                <EmptyState />
            ) : (
                <div className="mt-6 rounded-xl border bg-card">
                    <div
                        className={`${columns} border-b px-5 py-2.5 text-xs font-medium tracking-wide text-subtle uppercase max-md:hidden`}
                    >
                        <span>{t('automations.columns.automation')}</span>
                        <span>{t('automations.columns.version')}</span>
                        <span>{t('automations.columns.lastRun')}</span>
                        <span className="text-right">{t('automations.columns.runs')}</span>
                        <span className="sr-only">{t('automations.columns.enabled')}</span>
                        <span />
                    </div>
                    <ul className="divide-y">
                        {automations.map((automation) => (
                            <Row key={automation.id} automation={automation} />
                        ))}
                    </ul>
                </div>
            )}
        </>
    );
}

Index.layout = (page: ReactNode) => <AppLayout>{page}</AppLayout>;

function editHref(automation: { id: string; origin: AutomationSummary['origin'] }) {
    return automation.origin === 'rule'
        ? `/automations/${automation.id}/rule/edit`
        : `/automations/${automation.id}/edit`;
}

function Row({ automation }: { automation: AutomationSummary }) {
    const [enabled, setEnabled] = useState(automation.enabled);
    const [archiving, setArchiving] = useState(false);
    const Icon = automation.trigger_type ? nodeIcons[automation.trigger_type] : Workflow;
    const canEnable = automation.published_version !== null;

    function toggle(next: boolean) {
        setEnabled(next);
        router.visit(`/automations/${automation.id}/activation`, {
            method: next ? 'post' : 'delete',
            preserveScroll: true,
            preserveState: true,
            onError: () => setEnabled(!next),
        });
    }

    return (
        <li className={`${columns} group/row relative gap-y-3 px-5 py-4`}>
            <div className="flex min-w-0 items-center gap-3">
                <span
                    className={cn(
                        'flex size-9 shrink-0 items-center justify-center rounded-lg',
                        categoryStyles.trigger.tile,
                        !enabled && 'opacity-60',
                    )}
                >
                    <Icon className="size-4" />
                </span>
                <div className="min-w-0">
                    <div className="flex items-center gap-2">
                        <Link
                            href={editHref(automation)}
                            className="truncate font-medium outline-none hover:underline focus-visible:underline"
                        >
                            {automation.name}
                        </Link>
                        {automation.origin === 'rule' && (
                            <span className="shrink-0 rounded-full border px-1.5 text-[11px] text-muted-foreground">
                                {t('automations.origin.rule')}
                            </span>
                        )}
                    </div>
                    <p className="truncate text-sm text-muted-foreground">
                        {automation.trigger_type
                            ? t('automations.list.when', {
                                  trigger: nodeTitle(automation.trigger_type),
                                  scope: automation.scope
                                      ? describeScope(automation.scope, automation.scope_labels ?? [])
                                      : t('automations.scope.summary.all'),
                              })
                            : t('automations.list.noTrigger')}
                    </p>
                </div>
            </div>

            <div className="flex flex-wrap items-center gap-1.5 text-xs max-md:pl-12">
                {automation.published_version === null ? (
                    <span className="rounded-full border border-dashed px-2 py-0.5 text-muted-foreground">
                        {t('automations.status.draft')}
                    </span>
                ) : (
                    <span className="rounded-full bg-status-up/12 px-2 py-0.5 font-medium text-status-up">
                        {t('automations.status.live', { version: automation.published_version })}
                    </span>
                )}
                {automation.has_unpublished_changes && automation.published_version !== null && (
                    <WithTooltip label={t('automations.status.unpublishedHint')}>
                        <span
                            className="size-2 rounded-full bg-status-degraded"
                            aria-label={t('automations.status.unpublished')}
                        />
                    </WithTooltip>
                )}
            </div>

            <div className="text-sm max-md:pl-12">
                {automation.last_run ? (
                    <Link
                        href={`/automations/${automation.id}/runs/${automation.last_run.id}`}
                        className="flex items-center gap-2 outline-none hover:underline focus-visible:underline"
                    >
                        <RunStatusBadge status={automation.last_run.status} className="h-5 px-1.5" />
                        <span className="text-xs text-muted-foreground">
                            {formatRelative(automation.last_run.started_at)}
                        </span>
                    </Link>
                ) : (
                    <span className="text-xs text-subtle">{t('automations.list.neverRan')}</span>
                )}
            </div>

            <span
                className="text-right font-mono text-sm tabular-nums max-md:hidden"
                title={t('automations.list.runsHint')}
            >
                {formatCount(automation.runs_last_7_days)}
            </span>

            <WithTooltip label={canEnable ? null : t('automations.enabled.needsPublish')}>
                <span className="flex justify-end max-md:hidden">
                    <Switch
                        checked={enabled}
                        disabled={!canEnable}
                        onCheckedChange={toggle}
                        aria-label={t('automations.enabled.toggle', { name: automation.name })}
                    />
                </span>
            </WithTooltip>

            <div className="flex justify-end max-md:absolute max-md:right-4">
                <RowActions label={t('automations.list.actions', { name: automation.name })}>
                    <DropdownMenuItem onSelect={() => router.visit(editHref(automation))}>
                        <Pencil /> {t('automations.list.edit')}
                    </DropdownMenuItem>
                    <DropdownMenuItem onSelect={() => router.visit(`/automations/${automation.id}/runs`)}>
                        <ListChecks /> {t('automations.list.runs')}
                    </DropdownMenuItem>
                    {canEnable && (
                        <DropdownMenuItem className="md:hidden" onSelect={() => toggle(!enabled)}>
                            {enabled ? t('automations.enabled.disable') : t('automations.enabled.enable')}
                        </DropdownMenuItem>
                    )}
                    <DropdownMenuSeparator />
                    <DropdownMenuItem variant="destructive" onSelect={() => setArchiving(true)}>
                        {t('automations.archive.action')}
                    </DropdownMenuItem>
                </RowActions>
            </div>

            <ArchiveDialog
                open={archiving}
                onOpenChange={setArchiving}
                onConfirm={() => router.delete(`/automations/${automation.id}`, { preserveScroll: true })}
            />
        </li>
    );
}

function SilentMonitors({ monitors }: { monitors: MonitorRef[] }) {
    const shown = monitors.slice(0, 4);
    const query = new URLSearchParams({ monitors: monitors.map((monitor) => monitor.id).join(',') });

    return (
        <section
            aria-labelledby="silent-monitors"
            className="mt-6 flex flex-wrap items-center gap-4 rounded-xl border border-status-degraded/40 bg-status-degraded/8 px-5 py-4"
        >
            <span className="flex size-9 shrink-0 items-center justify-center rounded-full bg-status-degraded/15 text-status-degraded">
                <BellOff className="size-4" />
            </span>
            <div className="min-w-60 flex-1">
                <h2 id="silent-monitors" className="text-sm font-semibold">
                    {plural('automations.silent.title', monitors.length)}
                </h2>
                <p className="mt-0.5 text-sm text-muted-foreground">
                    {t('automations.silent.description')}{' '}
                    {shown.map((monitor, index) => (
                        <span key={monitor.id}>
                            <Link
                                href={`/monitors/${monitor.id}`}
                                className="font-medium text-foreground hover:underline"
                            >
                                {monitor.name}
                            </Link>
                            {index < shown.length - 1 ? ', ' : ''}
                        </span>
                    ))}
                    {monitors.length > shown.length &&
                        ` ${t('automations.silent.more', { count: monitors.length - shown.length })}`}
                </p>
            </div>
            <Button asChild size="sm" variant="outline">
                <Link href={`/automations/rules/create?${query.toString()}`}>
                    <Zap /> {t('automations.silent.fix')}
                </Link>
            </Button>
        </section>
    );
}

function EmptyState() {
    return (
        <div className="mt-6 flex flex-col items-center gap-3 rounded-xl border border-dashed px-6 py-20 text-center">
            <span className="flex size-10 items-center justify-center rounded-full bg-brand-soft text-brand">
                <Workflow className="size-5" />
            </span>
            <h2 className="font-medium">{t('automations.emptyList.title')}</h2>
            <p className="max-w-md text-sm text-muted-foreground">{t('automations.emptyList.description')}</p>
            <div className="mt-2 flex flex-wrap justify-center gap-2">
                <Button asChild size="sm" variant="outline">
                    <Link href="/automations/rules/create">
                        <Zap /> {t('automations.newRule')}
                    </Link>
                </Button>
                <Button asChild size="sm">
                    <Link href="/automations/create">
                        <Plus /> {t('automations.new')}
                    </Link>
                </Button>
            </div>
        </div>
    );
}
