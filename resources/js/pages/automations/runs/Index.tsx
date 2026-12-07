import { Head, Link, router } from '@inertiajs/react';
import { ChevronLeft, ChevronRight, History } from 'lucide-react';
import type { ReactNode } from 'react';

import { RunStatusBadge } from '@/components/automations/run-timeline';
import { AppLayout } from '@/layouts/app-layout';
import { nodeTitle, reasonText } from '@/lib/automations';
import { formatDateTime, formatSpan } from '@/lib/format';
import { t } from '@/lib/i18n';
import type { RunSummary, RunsIndexProps } from '@/types/automations';

export default function Index({ automation, runs }: RunsIndexProps) {
    return (
        <>
            <Head title={t('automations.runs.title', { name: automation.name })} />

            <Link
                href={`/automations/${automation.id}/edit`}
                className="inline-flex items-center gap-1 text-sm text-muted-foreground transition-colors hover:text-foreground"
            >
                <ChevronLeft className="size-4" /> {automation.name}
            </Link>
            <h1 className="mt-2 text-2xl font-semibold tracking-tight">{t('automations.runs.heading')}</h1>
            <p className="mt-1 text-sm text-muted-foreground">{t('automations.runs.description')}</p>

            {runs.length === 0 ? (
                <div className="mt-6 flex flex-col items-center gap-3 rounded-xl border border-dashed px-6 py-20 text-center">
                    <span className="flex size-10 items-center justify-center rounded-full bg-brand-soft text-brand">
                        <History className="size-5" />
                    </span>
                    <h2 className="font-medium">{t('automations.runs.empty.title')}</h2>
                    <p className="max-w-sm text-sm text-muted-foreground">{t('automations.runs.empty.description')}</p>
                </div>
            ) : (
                <div className="mt-6 overflow-x-auto rounded-xl border bg-card">
                    <table className="w-full min-w-[48rem] text-sm">
                        <thead>
                            <tr className="border-b text-left text-xs font-medium tracking-wide text-subtle uppercase">
                                <th className="px-5 py-2.5 font-medium">{t('automations.runs.columns.status')}</th>
                                <th className="px-3 py-2.5 font-medium">{t('automations.runs.columns.version')}</th>
                                <th className="px-3 py-2.5 font-medium">{t('automations.runs.columns.monitor')}</th>
                                <th className="px-3 py-2.5 font-medium">{t('automations.runs.columns.event')}</th>
                                <th className="px-3 py-2.5 font-medium">{t('automations.runs.columns.started')}</th>
                                <th className="px-3 py-2.5 text-right font-medium">
                                    {t('automations.runs.columns.duration')}
                                </th>
                                <th className="px-3 py-2.5 font-medium">{t('automations.runs.columns.note')}</th>
                                <th className="w-8" />
                            </tr>
                        </thead>
                        <tbody className="divide-y">
                            {runs.map((run) => (
                                <RunRow key={run.id} run={run} href={`/automations/${automation.id}/runs/${run.id}`} />
                            ))}
                        </tbody>
                    </table>
                </div>
            )}
        </>
    );
}

Index.layout = (page: ReactNode) => <AppLayout>{page}</AppLayout>;

function RunRow({ run, href }: { run: RunSummary; href: string }) {
    const note = run.error ?? (run.reason ? t('automations.runs.reason', { reason: reasonText(run.reason) }) : null);

    return (
        <tr onClick={() => router.visit(href)} className="group cursor-pointer transition-colors hover:bg-accent/50">
            <td className="px-5 py-3">
                <div className="flex items-center gap-2">
                    <Link
                        href={href}
                        className="rounded-full outline-none focus-visible:ring-[3px] focus-visible:ring-ring/50"
                    >
                        <RunStatusBadge status={run.status} />
                    </Link>
                    {run.mode === 'test' && (
                        <span className="rounded-full border border-dashed px-1.5 text-[11px] text-muted-foreground">
                            {t('automations.runs.test')}
                        </span>
                    )}
                </div>
            </td>
            <td className="px-3 py-3 font-mono text-xs text-muted-foreground">v{run.flow_version_number}</td>
            <td className="max-w-48 truncate px-3 py-3">{run.monitor?.name ?? '–'}</td>
            <td className="px-3 py-3 text-muted-foreground">{nodeTitle(run.event_type)}</td>
            <td className="px-3 py-3 font-mono text-xs whitespace-nowrap text-muted-foreground">
                {formatDateTime(run.started_at)}
            </td>
            <td className="px-3 py-3 text-right font-mono text-xs text-muted-foreground tabular-nums">
                {run.finished_at ? formatSpan(run.started_at, run.finished_at) : '…'}
            </td>
            <td
                className={`max-w-64 truncate px-3 py-3 text-xs ${run.error ? 'text-destructive' : 'text-muted-foreground'}`}
                title={note ?? undefined}
            >
                {note ?? ''}
            </td>
            <td className="pr-4 text-subtle">
                <ChevronRight className="size-4 transition-transform group-hover:translate-x-0.5" />
            </td>
        </tr>
    );
}
