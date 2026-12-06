import { Head, Link } from '@inertiajs/react';
import { ChevronLeft } from 'lucide-react';
import type { ReactNode } from 'react';

import { CheckList } from '@/components/check-list';
import { StatusDot } from '@/components/status-dot';
import { Button } from '@/components/ui/button';
import { useLive } from '@/hooks/use-live';
import { AppLayout } from '@/layouts/app-layout';
import { formatCount, formatDateTime, formatRelative, formatSpan } from '@/lib/format';
import { t } from '@/lib/i18n';
import { cn } from '@/lib/utils';
import type { CheckResult, IncidentSummary } from '@/types';

interface Props {
    incident: IncidentSummary;
    /** The monitor's checks from shortly before the incident to shortly after it, newest first. */
    results: CheckResult[];
}

export default function Show({ incident, results }: Props) {
    useLive(['incident', 'results']);

    const isOpen = incident.resolved_at === null;
    const started = new Date(incident.started_at).getTime();
    const ended = incident.resolved_at ? new Date(incident.resolved_at).getTime() : Infinity;
    // A failed check belongs to the outage wherever it falls: the check that opens an incident is stamped just
    // before it, and with retries a few more come first.
    const isDuring = (result: CheckResult) => {
        const time = new Date(result.checked_at).getTime();

        return !result.up || (time >= started && time <= ended);
    };
    const failed = results.filter((result) => !result.up).length;

    return (
        <>
            <Head title={`${incident.monitor.name} · ${t('incidents.title')}`} />

            <Link
                href="/incidents"
                className="inline-flex items-center gap-1 text-sm text-muted-foreground transition-colors hover:text-foreground"
            >
                <ChevronLeft className="size-4" /> {t('incidents.back')}
            </Link>

            <div className="mt-2 flex flex-wrap items-start justify-between gap-4">
                <div className="min-w-0">
                    <h1 className="flex items-center gap-3 text-2xl font-semibold tracking-tight">
                        <StatusDot status={isOpen ? 'down' : 'paused'} className="size-3" still={!isOpen} />
                        <span className="truncate">{incident.cause ?? t('incidents.unknown')}</span>
                    </h1>
                    <p className="mt-1 flex min-w-0 items-center gap-1.5 text-sm text-muted-foreground">
                        <span className="truncate font-medium text-foreground">{incident.monitor.name}</span>
                        {incident.monitor.target && (
                            <>
                                <span aria-hidden className="text-subtle">
                                    ·
                                </span>
                                <span className="truncate font-mono">{incident.monitor.target}</span>
                            </>
                        )}
                    </p>
                </div>
                <Button variant="outline" size="sm" asChild>
                    <Link href={`/monitors/${incident.monitor.id}`}>{t('incidents.show.monitor')}</Link>
                </Button>
            </div>

            <dl className="mt-6 grid grid-cols-2 gap-3 lg:grid-cols-4">
                <Fact
                    label={t('incidents.show.status')}
                    value={isOpen ? t('incidents.ongoing') : t('incidents.show.resolved')}
                    className={isOpen ? 'text-status-down' : undefined}
                />
                <Fact
                    label={t('incidents.show.started')}
                    value={formatDateTime(incident.started_at)}
                    detail={formatRelative(incident.started_at)}
                />
                <Fact
                    label={t('incidents.show.ended')}
                    value={incident.resolved_at ? formatDateTime(incident.resolved_at) : t('incidents.show.stillDown')}
                />
                <Fact
                    label={t('incidents.show.duration')}
                    value={formatSpan(incident.started_at, incident.resolved_at ?? new Date().toISOString())}
                    detail={`${formatCount(failed)} ${t('incidents.show.failed').toLowerCase()}`}
                />
            </dl>

            <section className="mt-3 rounded-xl border bg-card">
                <div className="flex flex-wrap items-baseline justify-between gap-x-4 gap-y-1 border-b px-5 py-3">
                    <h2 className="text-sm font-semibold">{t('incidents.show.checks')}</h2>
                    <span className="text-xs text-subtle">{t('incidents.show.checksHint')}</span>
                </div>
                {results.length === 0 ? (
                    <p className="px-5 py-10 text-center text-sm text-muted-foreground">
                        {t('incidents.show.noChecks')}
                    </p>
                ) : (
                    // The checks outside the incident give its before and after, so they sit back a little.
                    <CheckList results={results} rowClassName={(result) => cn(!isDuring(result) && 'opacity-60')} />
                )}
            </section>
        </>
    );
}

Show.layout = (page: ReactNode) => <AppLayout>{page}</AppLayout>;

function Fact({
    label,
    value,
    detail,
    className,
}: {
    label: string;
    value: string;
    detail?: string;
    className?: string;
}) {
    return (
        <div className="rounded-xl border bg-card px-5 py-4">
            <dt className="text-xs font-medium tracking-wide text-subtle uppercase">{label}</dt>
            <dd className="mt-1 grid gap-0.5">
                <span className={cn('truncate font-mono text-base font-medium tabular-nums', className)}>{value}</span>
                {detail && <span className="truncate text-xs text-muted-foreground">{detail}</span>}
            </dd>
        </div>
    );
}
