import { SelectInput } from '@/components/select-input';
import { Link, useForm } from '@inertiajs/react';
import { useState, type FormEvent } from 'react';

import { DurationInput } from '@/components/automations/pickers';
import { channelGroups, channelIcons } from '@/components/channel-icon';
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
import type { BackupChoice, ChannelFormData, ChannelKind, ChannelRateLimit } from '@/types';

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
        user_key: '',
        device: '',
        emergency: false,
        homeserver: '',
        room_id: '',
        config_key: '',
        tags: '',
        username: '',
        password: '',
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
            | 'routing_key'
            | 'user_key'
            | 'device'
            | 'homeserver'
            | 'room_id'
            | 'config_key'
            | 'tags'
            | 'username'
            | 'password',
    ) => ({
        name,
        value: data[name] ?? '',
        error: errors[name],
        onChange: (event: { target: { value: string } }) => form.setData(name, event.target.value),
    });

    return (
        <form onSubmit={submit} className="grid gap-6">
            <Section title={t('notifications.form.where')}>
                <div role="radiogroup" aria-label={t('notifications.form.where')} className="grid gap-4">
                    {channelGroups.map((group) => (
                        <div key={group.key} className="grid gap-2">
                            <p className="text-xs font-medium text-muted-foreground">
                                {t(`notifications.kindGroup.${group.key}`)}
                            </p>
                            <div className="grid grid-cols-2 gap-2 sm:grid-cols-3">
                                {group.kinds.map((kind) => (
                                    <KindOption
                                        key={kind}
                                        kind={kind}
                                        checked={data.kind === kind}
                                        onSelect={() => form.setData('kind', kind)}
                                    />
                                ))}
                            </div>
                        </div>
                    ))}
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

                {(data.kind === 'slack' ||
                    data.kind === 'discord' ||
                    data.kind === 'teams' ||
                    data.kind === 'mattermost' ||
                    data.kind === 'google_chat') && (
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

                {data.kind === 'gotify' && (
                    <div className="grid gap-4 sm:grid-cols-2">
                        <Field
                            {...text('url')}
                            type="url"
                            label={t('notifications.form.ownServer')}
                            hint={t('notifications.form.gotifyServerHint')}
                            placeholder="https://gotify.example.com"
                            className="font-mono"
                        />
                        <Field
                            {...text('access_token')}
                            label={t('notifications.form.appToken')}
                            hint={t('notifications.form.gotifyTokenHint')}
                            className="font-mono"
                            autoComplete="off"
                        />
                    </div>
                )}

                {data.kind === 'pushover' && (
                    <>
                        <div className="grid gap-4 sm:grid-cols-2">
                            <Field
                                {...text('access_token')}
                                label={t('notifications.form.appToken')}
                                hint={t('notifications.form.pushoverTokenHint')}
                                className="font-mono"
                                autoComplete="off"
                            />
                            <Field
                                {...text('user_key')}
                                label={t('notifications.form.userKey')}
                                hint={t('notifications.form.userKeyHint')}
                                className="font-mono"
                                autoComplete="off"
                            />
                        </div>
                        <Field
                            {...text('device')}
                            label={t('notifications.form.device')}
                            hint={t('notifications.form.deviceHint')}
                            className="font-mono"
                            autoComplete="off"
                        />
                        <div className="flex items-start gap-2">
                            <Checkbox
                                id="emergency"
                                checked={data.emergency ?? false}
                                onCheckedChange={(checked) => form.setData('emergency', checked === true)}
                                aria-describedby="emergency-hint"
                            />
                            <div className="grid gap-1">
                                <Label htmlFor="emergency" className="font-normal">
                                    {t('notifications.form.emergency')}
                                </Label>
                                <p id="emergency-hint" className="text-sm text-muted-foreground">
                                    {t('notifications.form.emergencyHint')}
                                </p>
                            </div>
                        </div>
                    </>
                )}

                {data.kind === 'matrix' && (
                    <>
                        <div className="grid gap-4 sm:grid-cols-2">
                            <Field
                                {...text('homeserver')}
                                type="url"
                                label={t('notifications.form.homeserver')}
                                hint={t('notifications.form.homeserverHint')}
                                placeholder="https://matrix.example.com"
                                className="font-mono"
                            />
                            <Field
                                {...text('room_id')}
                                label={t('notifications.form.roomId')}
                                hint={t('notifications.form.roomIdHint')}
                                placeholder="!abc:example.com"
                                className="font-mono"
                                autoComplete="off"
                            />
                        </div>
                        <Field
                            {...text('access_token')}
                            label={t('notifications.form.matrixToken')}
                            hint={t('notifications.form.matrixTokenHint')}
                            className="font-mono"
                            autoComplete="off"
                        />
                    </>
                )}

                {data.kind === 'apprise' && (
                    <>
                        <div className="grid gap-4 sm:grid-cols-2">
                            <Field
                                {...text('url')}
                                type="url"
                                label={t('notifications.form.ownServer')}
                                hint={t('notifications.form.appriseServerHint')}
                                placeholder="https://apprise.example.com"
                                className="font-mono"
                            />
                            <Field
                                {...text('config_key')}
                                label={t('notifications.form.configKey')}
                                hint={t('notifications.form.configKeyHint')}
                                className="font-mono"
                                autoComplete="off"
                            />
                        </div>
                        <Field
                            {...text('tags')}
                            label={t('notifications.form.tags')}
                            hint={t('notifications.form.tagsHint')}
                            className="font-mono"
                            autoComplete="off"
                        />
                        <div className="grid gap-4 sm:grid-cols-2">
                            <Field
                                {...text('username')}
                                label={t('notifications.form.username')}
                                hint={t('notifications.form.usernameHint')}
                                autoComplete="off"
                            />
                            <Field
                                {...text('password')}
                                type="password"
                                label={t('notifications.form.password')}
                                autoComplete="new-password"
                            />
                        </div>
                        <p className="text-sm text-muted-foreground">{t('notifications.form.appriseNote')}</p>
                    </>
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
                    <SelectInput
                        id="backup_channel_id"
                        name="backup_channel_id"
                        value={data.backup_channel_id ?? ''}
                        disabled={backups.length === 0}
                        aria-describedby="backup_channel_id-hint"
                        aria-invalid={errors.backup_channel_id ? true : undefined}
                        onChange={(id) => form.setData('backup_channel_id', id || null)}
                        className="w-full sm:max-w-xs"
                        options={[
                            { value: '', label: t('notifications.form.backupNone') },
                            ...backups.map((backup) => ({
                                value: backup.id,
                                label: `${backup.name} (${t(`notifications.kind.${backup.kind}`)})`,
                            })),
                        ]}
                    />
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

function KindOption({ kind, checked, onSelect }: { kind: ChannelKind; checked: boolean; onSelect: () => void }) {
    const Icon = channelIcons[kind];

    return (
        <button
            type="button"
            role="radio"
            aria-checked={checked}
            onClick={onSelect}
            className={cn(
                'flex flex-col items-start gap-1 rounded-lg border p-3 text-left transition-colors outline-none hover:border-border-strong focus-visible:ring-[3px] focus-visible:ring-ring/50',
                checked && 'border-brand bg-brand-soft hover:border-brand',
            )}
        >
            <span className="flex items-center gap-2 text-sm font-medium">
                <Icon className={cn('size-4 text-muted-foreground', checked && 'text-brand')} />
                {t(`notifications.kind.${kind}`)}
            </span>
            <span className="text-xs text-muted-foreground">{t(`notifications.kindDescription.${kind}`)}</span>
        </button>
    );
}
