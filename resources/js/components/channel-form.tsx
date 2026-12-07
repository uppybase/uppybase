import { Link, useForm } from '@inertiajs/react';
import { useState, type FormEvent } from 'react';

import { DurationInput } from '@/components/automations/pickers';
import { channelIcons, channelKinds } from '@/components/channel-icon';
import { Field } from '@/components/field';
import { CountInput, LimitToggle } from '@/components/limit-field';
import { Section } from '@/components/section';
import { Segmented } from '@/components/segmented';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import { Label } from '@/components/ui/label';
import { keepErrorsInView } from '@/lib/form';
import { t } from '@/lib/i18n';
import { cn } from '@/lib/utils';
import type { BackupChoice, ChannelFormData, ChannelRateLimit } from '@/types';

const defaultRateLimit: ChannelRateLimit = { count: 30, window_seconds: 600 };
const attemptChoices = ['1', '2', '3', '4', '5'] as const;

interface Props {
    channel: ChannelFormData;
    /** The other channels, which this one may fall back to. */
    backups: BackupChoice[];
    submitLabel: string;
}

export function ChannelForm({ channel, backups, submitLabel }: Props) {
    const form = useForm<ChannelFormData>({
        to: '',
        webhook_url: '',
        url: '',
        bot_token: '',
        chat_id: '',
        topic: '',
        access_token: '',
        routing_key: '',
        ...channel,
        // Older servers may not send these yet; a channel then starts with the defaults.
        rate_limit: channel.rate_limit === undefined ? defaultRateLimit : channel.rate_limit,
        retry_attempts: channel.retry_attempts ?? 3,
        backup_channel_id: channel.backup_channel_id ?? null,
    });
    const { data, errors } = form;
    const [lastRateLimit, setLastRateLimit] = useState(data.rate_limit ?? defaultRateLimit);
    const fieldErrors = errors as Record<string, string | undefined>;
    const rateLimitError =
        fieldErrors['rate_limit.count'] ?? fieldErrors['rate_limit.window_seconds'] ?? fieldErrors.rate_limit;

    function setRateLimit(rateLimit: ChannelRateLimit) {
        setLastRateLimit(rateLimit);
        form.setData('rate_limit', rateLimit);
    }

    function submit(event: FormEvent) {
        event.preventDefault();

        if (channel.id) {
            form.put(`/notifications/${channel.id}`, keepErrorsInView);
        } else {
            form.post('/notifications', keepErrorsInView);
        }
    }

    const text = (
        name:
            | 'name'
            | 'to'
            | 'webhook_url'
            | 'url'
            | 'bot_token'
            | 'chat_id'
            | 'topic'
            | 'access_token'
            | 'routing_key',
    ) => ({
        name,
        value: data[name] ?? '',
        error: errors[name],
        onChange: (event: { target: { value: string } }) => form.setData(name, event.target.value),
    });

    return (
        <form onSubmit={submit} className="grid gap-6">
            <Section title={t('notifications.form.where')}>
                <div
                    role="radiogroup"
                    aria-label={t('notifications.form.where')}
                    className="grid grid-cols-2 gap-2 sm:grid-cols-3"
                >
                    {channelKinds.map((kind) => {
                        const Icon = channelIcons[kind];

                        return (
                            <button
                                key={kind}
                                type="button"
                                role="radio"
                                aria-checked={data.kind === kind}
                                onClick={() => form.setData('kind', kind)}
                                className={cn(
                                    'flex flex-col items-start gap-1 rounded-lg border p-3 text-left transition-colors outline-none hover:border-border-strong focus-visible:ring-[3px] focus-visible:ring-ring/50',
                                    data.kind === kind && 'border-brand bg-brand-soft hover:border-brand',
                                )}
                            >
                                <span className="flex items-center gap-2 text-sm font-medium">
                                    <Icon
                                        className={cn(
                                            'size-4 text-muted-foreground',
                                            data.kind === kind && 'text-brand',
                                        )}
                                    />
                                    {t(`notifications.kind.${kind}`)}
                                </span>
                                <span className="text-xs text-muted-foreground">
                                    {t(`notifications.kindDescription.${kind}`)}
                                </span>
                            </button>
                        );
                    })}
                </div>
                {errors.kind && <p className="text-sm text-destructive">{errors.kind}</p>}

                <Field
                    {...text('name')}
                    label={t('notifications.form.name')}
                    placeholder={t('notifications.form.namePlaceholder')}
                />

                {data.kind === 'email' && (
                    <Field
                        {...text('to')}
                        type="email"
                        label={t('notifications.form.to')}
                        hint={t('notifications.form.toHint')}
                        placeholder="ops@example.com"
                    />
                )}

                {(data.kind === 'slack' || data.kind === 'discord' || data.kind === 'teams') && (
                    <Field
                        {...text('webhook_url')}
                        type="url"
                        label={t('notifications.form.webhookUrl')}
                        hint={t(`notifications.form.${data.kind}Hint`)}
                        className="font-mono"
                    />
                )}

                {data.kind === 'ntfy' && (
                    <>
                        <div className="grid gap-4 sm:grid-cols-2">
                            <Field
                                {...text('topic')}
                                label={t('notifications.form.topic')}
                                hint={t('notifications.form.topicHint')}
                                className="font-mono"
                                autoComplete="off"
                            />
                            <Field
                                {...text('url')}
                                type="url"
                                label={t('notifications.form.server')}
                                hint={t('notifications.form.serverHint')}
                                placeholder="https://ntfy.sh"
                                className="font-mono"
                            />
                        </div>
                        <Field
                            {...text('access_token')}
                            label={t('notifications.form.accessToken')}
                            hint={t('notifications.form.accessTokenHint')}
                            className="font-mono"
                            autoComplete="off"
                        />
                    </>
                )}

                {data.kind === 'pagerduty' && (
                    <Field
                        {...text('routing_key')}
                        label={t('notifications.form.routingKey')}
                        hint={t('notifications.form.routingKeyHint')}
                        className="font-mono"
                        autoComplete="off"
                    />
                )}

                {data.kind === 'telegram' && (
                    <div className="grid gap-4 sm:grid-cols-2">
                        <Field
                            {...text('bot_token')}
                            label={t('notifications.form.botToken')}
                            hint={t('notifications.form.botTokenHint')}
                            className="font-mono"
                            autoComplete="off"
                        />
                        <Field
                            {...text('chat_id')}
                            label={t('notifications.form.chatId')}
                            hint={t('notifications.form.chatIdHint')}
                            className="font-mono"
                        />
                    </div>
                )}

                {data.kind === 'webhook' && (
                    <Field
                        {...text('url')}
                        type="url"
                        label={t('notifications.form.url')}
                        hint={t('notifications.form.urlHint')}
                        placeholder="https://example.com/hooks/uptime"
                        className="font-mono"
                    />
                )}

                <div className="flex items-center gap-2">
                    <Checkbox
                        id="enabled"
                        checked={data.enabled}
                        onCheckedChange={(checked) => form.setData('enabled', checked === true)}
                    />
                    <Label htmlFor="enabled" className="font-normal">
                        {t('notifications.form.enabled')}
                    </Label>
                </div>
            </Section>

            <Section title={t('notifications.form.delivery')} description={t('notifications.form.deliveryDescription')}>
                <LimitToggle
                    title={t('notifications.form.rateLimit')}
                    description={t('notifications.form.rateLimitHint')}
                    enabled={data.rate_limit !== null}
                    onEnabledChange={(enabled) => form.setData('rate_limit', enabled ? lastRateLimit : null)}
                    off={t('notifications.noLimitHint')}
                >
                    {data.rate_limit && (
                        <div className="flex flex-wrap items-start gap-2">
                            <span className="leading-9">{t('notifications.form.rateLimitBefore')}</span>
                            <CountInput
                                value={data.rate_limit.count}
                                max={10_000}
                                label={t('notifications.form.rateLimitCount')}
                                onChange={(count) => setRateLimit({ ...lastRateLimit, count })}
                                className="h-9"
                            />
                            <span className="leading-9">{t('notifications.form.rateLimitMiddle')}</span>
                            <DurationInput
                                label={t('notifications.form.rateLimitWindow')}
                                value={data.rate_limit.window_seconds}
                                presetValues={[60, 600, 3600]}
                                onChange={(window_seconds) => setRateLimit({ ...lastRateLimit, window_seconds })}
                            />
                        </div>
                    )}
                </LimitToggle>
                {rateLimitError && <p className="text-sm text-destructive">{rateLimitError}</p>}

                <div className="grid content-start gap-2">
                    <Label>{t('notifications.form.attempts')}</Label>
                    <div>
                        <Segmented<(typeof attemptChoices)[number]>
                            label={t('notifications.form.attempts')}
                            value={String(data.retry_attempts) as (typeof attemptChoices)[number]}
                            options={attemptChoices.map((value) => ({ value, label: value }))}
                            onChange={(value) => form.setData('retry_attempts', Number(value))}
                        />
                    </div>
                    {errors.retry_attempts ? (
                        <p className="text-sm text-destructive">{errors.retry_attempts}</p>
                    ) : (
                        <p className="text-sm text-muted-foreground">
                            {data.retry_attempts === 1
                                ? t('notifications.form.attemptsOne')
                                : t('notifications.form.attemptsOther', { count: data.retry_attempts })}
                            {' · '}
                            {t('notifications.form.attemptsHint')}
                        </p>
                    )}
                </div>

                <div className="grid content-start gap-2">
                    <Label htmlFor="backup_channel_id">{t('notifications.form.backup')}</Label>
                    <select
                        id="backup_channel_id"
                        name="backup_channel_id"
                        value={data.backup_channel_id ?? ''}
                        disabled={backups.length === 0}
                        aria-describedby="backup_channel_id-hint"
                        aria-invalid={errors.backup_channel_id ? true : undefined}
                        onChange={(event) => form.setData('backup_channel_id', event.target.value || null)}
                        className="h-9 w-full rounded-md border border-input bg-transparent px-3 text-sm shadow-xs outline-none focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 disabled:opacity-60 aria-invalid:border-destructive sm:max-w-xs dark:bg-input/30"
                    >
                        <option value="">{t('notifications.form.backupNone')}</option>
                        {backups.map((backup) => (
                            <option key={backup.id} value={backup.id}>
                                {backup.name} ({t(`notifications.kind.${backup.kind}`)})
                            </option>
                        ))}
                    </select>
                    {errors.backup_channel_id && <p className="text-sm text-destructive">{errors.backup_channel_id}</p>}
                    <p id="backup_channel_id-hint" className="text-sm text-muted-foreground">
                        {backups.length === 0
                            ? t('notifications.form.backupEmpty')
                            : t('notifications.form.backupHint')}
                    </p>
                </div>
            </Section>

            <div className="flex items-center justify-end gap-2">
                <Button variant="ghost" asChild>
                    <Link href="/notifications">{t('notifications.cancel')}</Link>
                </Button>
                <Button type="submit" disabled={form.processing}>
                    {submitLabel}
                </Button>
            </div>
        </form>
    );
}
