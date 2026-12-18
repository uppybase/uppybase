import { Head, Link, useForm } from '@inertiajs/react';
import { Hand, Info, OctagonAlert } from 'lucide-react';
import { useState, type FormEvent, type ReactNode } from 'react';

import { AlertingTabs } from '@/components/alerting-tabs';
import { channelIcons } from '@/components/channel-icon';
import { CountInput, LimitToggle } from '@/components/limit-field';
import { Section } from '@/components/section';
import { Button } from '@/components/ui/button';
import { AppLayout } from '@/layouts/app-layout';
import { plural } from '@/lib/automations';
import { formatCount, formatInterval, timeOptions } from '@/lib/format';
import { keepErrorsInView } from '@/lib/form';
import { t } from '@/lib/i18n';
import { cn } from '@/lib/utils';
import type { AlertingProps, HoldReason } from '@/types/automations';

const defaultLimit = 300;

const formatTime = (timestamp: string) =>
    new Intl.DateTimeFormat(document.documentElement.lang || 'en', { timeStyle: 'short', ...timeOptions() }).format(
        new Date(timestamp),
    );
const holdReasons: HoldReason[] = ['channel_limit', 'flow_limit', 'global_limit'];

export default function Limits({ settings, usage, channels }: AlertingProps) {
    const form = useForm({ max_alerts_per_hour: settings.max_alerts_per_hour });
    const [lastLimit, setLastLimit] = useState(settings.max_alerts_per_hour ?? defaultLimit);
    const limit = form.data.max_alerts_per_hour;

    function submit(event: FormEvent) {
        event.preventDefault();
        form.put('/alerting/limits', { ...keepErrorsInView, preserveScroll: true });
    }

    return (
        <>
            <Head title={t('alerting.title')} />
            <AlertingTabs />

            <div className="grid max-w-2xl gap-6">
                <div>
                    <h1 className="text-2xl font-semibold tracking-tight">{t('alerting.title')}</h1>
                    <p className="mt-1 text-sm text-muted-foreground">{t('alerting.description')}</p>
                </div>

                <p className="flex items-start gap-2.5 rounded-lg border bg-card px-4 py-3 text-sm text-muted-foreground">
                    <Info className="mt-0.5 size-4 shrink-0" />
                    {t('alerting.explainer')}
                </p>

                {usage.tripped_at && (
                    <div
                        role="alert"
                        className="flex items-start gap-3 rounded-xl border border-status-degraded/40 bg-status-degraded/10 p-4"
                    >
                        <OctagonAlert className="mt-0.5 size-5 shrink-0 text-status-degraded" />
                        <div className="grid gap-1">
                            <p className="text-sm font-semibold">
                                {t('alerting.usage.trippedTitle', { time: formatTime(usage.tripped_at) })}
                            </p>
                            <p className="text-sm text-muted-foreground">{t('alerting.usage.trippedDescription')}</p>
                        </div>
                    </div>
                )}

                <UsageMeter sent={usage.sent_last_hour} limit={settings.max_alerts_per_hour} />

                <form onSubmit={submit}>
                    <Section title={t('alerting.global.title')} description={t('alerting.global.description')}>
                        <LimitToggle
                            title={t('alerting.global.toggle')}
                            description={t('alerting.global.toggleHint')}
                            enabled={limit !== null}
                            onEnabledChange={(enabled) =>
                                form.setData('max_alerts_per_hour', enabled ? lastLimit : null)
                            }
                            off={t('alerting.global.off')}
                        >
                            <span>{t('alerting.global.before')}</span>
                            <CountInput
                                value={limit ?? lastLimit}
                                min={10}
                                label={t('alerting.global.toggle')}
                                onChange={(value) => {
                                    setLastLimit(value);
                                    form.setData('max_alerts_per_hour', value);
                                }}
                                className="h-9"
                            />
                            <span>{t('alerting.global.after')}</span>
                        </LimitToggle>
                        {form.errors.max_alerts_per_hour && (
                            <p className="text-sm text-destructive">{form.errors.max_alerts_per_hour}</p>
                        )}
                        <div className="flex justify-end">
                            <Button type="submit" disabled={form.processing || !form.isDirty}>
                                {t('alerting.global.save')}
                            </Button>
                        </div>
                    </Section>
                </form>

                <Section title={t('alerting.held.title')}>
                    {holdReasons.every((reason) => usage.held_last_day[reason] === 0) ? (
                        <p className="text-sm text-muted-foreground">{t('alerting.held.none')}</p>
                    ) : (
                        <dl className="grid gap-2 sm:grid-cols-3">
                            {holdReasons.map((reason) => {
                                const count = usage.held_last_day[reason];

                                return (
                                    <div key={reason} className="grid gap-1 rounded-lg border px-3 py-2.5">
                                        <dt className="text-xs text-muted-foreground">
                                            {t(`alerting.held.reasons.${reason}`)}
                                        </dt>
                                        <dd
                                            className={cn(
                                                'flex items-center gap-1.5 font-mono text-lg font-semibold tabular-nums',
                                                count > 0 ? 'text-status-degraded' : 'text-subtle',
                                            )}
                                        >
                                            {count > 0 && <Hand className="size-4" />}
                                            {formatCount(count)}
                                        </dd>
                                    </div>
                                );
                            })}
                        </dl>
                    )}
                </Section>

                <Section title={t('alerting.channels.title')} description={t('alerting.channels.description')}>
                    {channels.length === 0 ? (
                        <p className="text-sm text-muted-foreground">
                            {t('alerting.channels.empty')}{' '}
                            <Link href="/notifications/create" className="text-brand hover:underline">
                                {t('automations.targets.createChannel')}
                            </Link>
                        </p>
                    ) : (
                        <div className="-mx-5 -mb-5 overflow-x-auto border-t">
                            <table className="w-full text-sm">
                                <thead>
                                    <tr className="text-left text-xs text-muted-foreground">
                                        <th className="py-2 pr-2 pl-5 font-medium">{t('alerting.channels.name')}</th>
                                        <th className="px-2 py-2 font-medium">{t('alerting.channels.limit')}</th>
                                        <th className="px-2 py-2 text-right font-medium max-sm:pr-5">
                                            {t('alerting.channels.attempts')}
                                        </th>
                                        <th className="py-2 pr-5 pl-2 font-medium max-sm:hidden">
                                            {t('alerting.channels.backup')}
                                        </th>
                                    </tr>
                                </thead>
                                <tbody className="divide-y border-t">
                                    {channels.map((channel) => {
                                        const Icon = channelIcons[channel.kind];

                                        return (
                                            <tr key={channel.id} className="hover:bg-accent/50">
                                                <td className="py-2.5 pr-2 pl-5">
                                                    <Link
                                                        href={`/notifications/${channel.id}/edit`}
                                                        aria-label={t('alerting.channels.edit', { name: channel.name })}
                                                        className="flex items-center gap-2 font-medium outline-none hover:underline focus-visible:underline"
                                                    >
                                                        <Icon className="size-4 shrink-0 text-muted-foreground" />
                                                        <span className="truncate">{channel.name}</span>
                                                    </Link>
                                                    {channel.backup && (
                                                        <span className="mt-0.5 block pl-6 text-xs break-words text-muted-foreground sm:hidden">
                                                            {t('alerting.channels.backupTo', { name: channel.backup })}
                                                        </span>
                                                    )}
                                                </td>
                                                <td className="px-2 py-2.5 whitespace-nowrap">
                                                    {channel.rate_limit ? (
                                                        <span className="font-mono text-xs">
                                                            {t('alerting.channels.perWindow', {
                                                                count: formatCount(channel.rate_limit.count),
                                                                window: formatInterval(
                                                                    channel.rate_limit.window_seconds,
                                                                ),
                                                            })}
                                                        </span>
                                                    ) : (
                                                        <span className="rounded-full bg-status-degraded/15 px-1.5 text-[11px] font-medium text-status-degraded">
                                                            {t('alerting.channels.noLimit')}
                                                        </span>
                                                    )}
                                                </td>
                                                <td className="px-2 py-2.5 text-right font-mono text-xs tabular-nums max-sm:pr-5">
                                                    {channel.retry_attempts}×
                                                </td>
                                                <td className="py-2.5 pr-5 pl-2 max-sm:hidden">
                                                    {channel.backup ?? (
                                                        <span className="text-muted-foreground">
                                                            {t('alerting.channels.noBackup')}
                                                        </span>
                                                    )}
                                                </td>
                                            </tr>
                                        );
                                    })}
                                </tbody>
                            </table>
                        </div>
                    )}
                </Section>
            </div>
        </>
    );
}

/** Alerts sent in the last hour against the install-wide limit, filling calmly until it gets close. */
function UsageMeter({ sent, limit }: { sent: number; limit: number | null }) {
    const share = limit ? Math.min(sent / limit, 1) : 0;
    const tone = share >= 1 ? 'bg-destructive' : share >= 0.8 ? 'bg-status-degraded' : 'bg-brand';

    return (
        <section className="grid gap-3 rounded-xl border bg-card p-5">
            <div className="flex flex-wrap items-baseline justify-between gap-x-4 gap-y-1">
                <h2 className="text-sm font-semibold">{t('alerting.usage.title')}</h2>
                {limit !== null && (
                    <span className="text-xs text-muted-foreground">
                        {plural('alerting.usage.left', Math.max(limit - sent, 0))}
                    </span>
                )}
            </div>
            <p className="flex flex-wrap items-baseline gap-x-2">
                <span className="font-mono text-2xl font-semibold tabular-nums">{formatCount(sent)}</span>
                <span className="text-sm text-muted-foreground">
                    {limit === null
                        ? `${plural('alerting.usage.sent', sent)} · ${t('alerting.usage.noLimit')}`
                        : plural('alerting.usage.ofLimit', limit)}
                </span>
            </p>
            {limit !== null && (
                <div
                    role="meter"
                    aria-valuemin={0}
                    aria-valuemax={limit}
                    aria-valuenow={Math.min(sent, limit)}
                    aria-label={t('alerting.usage.title')}
                    className="h-2 overflow-hidden rounded-full bg-surface-raised"
                >
                    <div
                        className={cn('h-full rounded-full transition-[width] duration-500', tone)}
                        style={{ width: `${share * 100}%` }}
                    />
                </div>
            )}
        </section>
    );
}

Limits.layout = (page: ReactNode) => <AppLayout>{page}</AppLayout>;
