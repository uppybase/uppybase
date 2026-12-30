import { useForm } from '@inertiajs/react';
import type { FormEvent, ReactNode } from 'react';

import { Field } from '@/components/field';
import { Section } from '@/components/section';
import { Segmented } from '@/components/segmented';
import { Button } from '@/components/ui/button';
import { Label } from '@/components/ui/label';
import { keepErrorsInView } from '@/lib/form';
import { t } from '@/lib/i18n';
import { cn } from '@/lib/utils';

const providers = ['smtp', 'resend', 'postmark', 'mailersend', 'mailgun', 'shipmail'] as const;

type Provider = (typeof providers)[number];
type Encryption = 'tls' | 'starttls' | 'none';
type Region = 'us' | 'eu';

export interface MailSettings {
    provider: Provider;
    from_address: string;
    from_name: string | null;
    reply_to?: string | null;
    host?: string | null;
    port?: number | null;
    encryption?: Encryption | null;
    username?: string | null;
    domain?: string | null;
    region?: Region | null;
    /** Secrets stay on the server; these only say whether one is stored. */
    has_password?: boolean;
    has_api_key?: boolean;
    /** A Shipmail test key, which delivers nothing to anyone. */
    is_test_key?: boolean;
}

const encryptions: { value: Encryption; label: string }[] = [
    { value: 'starttls', label: 'STARTTLS' },
    { value: 'tls', label: 'TLS' },
    { value: 'none', label: t('mail.form.noEncryption') },
];

const regions: { value: Region; label: string }[] = [
    { value: 'us', label: 'US' },
    { value: 'eu', label: 'EU' },
];

const defaultPorts: Record<Encryption, string> = { starttls: '587', tls: '465', none: '25' };

interface Props {
    settings: MailSettings;
    /** Whether the settings come from the app, rather than from `.env`. */
    stored: boolean;
    action: string;
    submitLabel: string;
    /** Sits beside the submit button, such as a way to skip the form. */
    secondary?: ReactNode;
    /** Rendered below the form, told whether it has unsaved changes. */
    after?: (isDirty: boolean) => ReactNode;
}

export function MailForm({ settings, stored, action, submitLabel, secondary, after }: Props) {
    const form = useForm({
        provider: settings.provider,
        from_address: settings.from_address,
        from_name: settings.from_name ?? '',
        reply_to: settings.reply_to ?? '',
        host: settings.host ?? '',
        port: settings.port ? String(settings.port) : '',
        encryption: settings.encryption ?? ('starttls' as Encryption),
        username: settings.username ?? '',
        password: '',
        api_key: '',
        domain: settings.domain ?? '',
        region: settings.region ?? ('us' as Region),
    });
    const { data, errors } = form;
    const isStoredProvider = stored && data.provider === settings.provider;
    const keepsSecret = (has?: boolean) => (isStoredProvider && has ? t('mail.form.keepSecret') : undefined);
    // Dots stand in for a stored secret, which never leaves the server, so the field doesn't look empty.
    const storedSecret = (has?: boolean) => (isStoredProvider && has ? '••••••••••••' : undefined);

    function submit(event: FormEvent) {
        event.preventDefault();

        // Only the chosen provider's fields go along, so a leftover value from another provider can't block saving.
        form.transform((data) => ({
            provider: data.provider,
            from_address: data.from_address,
            from_name: data.from_name,
            reply_to: data.reply_to,
            ...(data.provider === 'smtp'
                ? {
                      host: data.host,
                      port: data.port === '' ? null : Number(data.port),
                      encryption: data.encryption,
                      username: data.username,
                      password: data.password,
                  }
                : { api_key: data.api_key }),
            ...(data.provider === 'mailgun' ? { domain: data.domain, region: data.region } : {}),
        }));
        form.put(action, { ...keepErrorsInView, onSuccess: () => form.reset('password', 'api_key') });
    }

    const text = (
        name:
            | 'from_address'
            | 'from_name'
            | 'reply_to'
            | 'host'
            | 'port'
            | 'username'
            | 'password'
            | 'api_key'
            | 'domain',
    ) => ({
        name,
        value: data[name],
        error: errors[name],
        onChange: (event: { target: { value: string } }) => form.setData(name, event.target.value),
    });

    return (
        <>
            <form onSubmit={submit} className="grid gap-6">
                <Section title={t('mail.form.provider')}>
                    <div
                        role="radiogroup"
                        aria-label={t('mail.form.provider')}
                        className="grid grid-cols-2 gap-2 sm:grid-cols-3"
                    >
                        {providers.map((provider) => (
                            <button
                                key={provider}
                                type="button"
                                role="radio"
                                aria-checked={data.provider === provider}
                                onClick={() => form.setData('provider', provider)}
                                className={cn(
                                    'flex flex-col items-start gap-1 rounded-lg border p-3 text-left transition-colors outline-none hover:border-border-strong focus-visible:ring-[3px] focus-visible:ring-ring/50',
                                    data.provider === provider && 'border-brand bg-brand-soft hover:border-brand',
                                )}
                            >
                                <span className="flex w-full items-center justify-between gap-2">
                                    <span className="text-sm font-medium">{t(`mail.provider.${provider}`)}</span>
                                    {stored && settings.provider === provider && (
                                        <span className="flex items-center gap-1.5 text-xs font-medium text-status-up">
                                            <span className="size-1.5 rounded-full bg-status-up" aria-hidden="true" />
                                            {t('mail.form.active')}
                                        </span>
                                    )}
                                </span>
                                <span className="text-xs text-muted-foreground">
                                    {t(`mail.providerDescription.${provider}`)}
                                </span>
                            </button>
                        ))}
                    </div>
                    {errors.provider && <p className="text-sm text-destructive">{errors.provider}</p>}

                    {data.provider === 'smtp' && (
                        <>
                            <div className="grid gap-4 sm:grid-cols-[minmax(0,1fr)_8rem]">
                                <Field
                                    {...text('host')}
                                    label={t('mail.form.host')}
                                    placeholder="smtp.example.com"
                                    className="font-mono"
                                />
                                <Field
                                    {...text('port')}
                                    type="number"
                                    min={1}
                                    max={65535}
                                    label={t('mail.form.port')}
                                    placeholder={defaultPorts[data.encryption]}
                                    className="font-mono"
                                />
                            </div>
                            <div className="grid content-start gap-2">
                                <Label>{t('mail.form.encryption')}</Label>
                                <div>
                                    <Segmented<Encryption>
                                        label={t('mail.form.encryption')}
                                        value={data.encryption}
                                        options={encryptions}
                                        onChange={(value) => form.setData('encryption', value)}
                                    />
                                </div>
                                {errors.encryption ? (
                                    <p className="text-sm text-destructive">{errors.encryption}</p>
                                ) : (
                                    <p className="text-sm text-muted-foreground">{t('mail.form.encryptionHint')}</p>
                                )}
                            </div>
                            <div className="grid gap-4 sm:grid-cols-2">
                                <Field
                                    {...text('username')}
                                    label={t('mail.form.username')}
                                    hint={t('mail.form.usernameHint')}
                                    autoComplete="off"
                                />
                                <Field
                                    {...text('password')}
                                    type="password"
                                    label={t('mail.form.password')}
                                    hint={keepsSecret(settings.has_password)}
                                    placeholder={storedSecret(settings.has_password)}
                                    autoComplete="new-password"
                                />
                            </div>
                        </>
                    )}

                    {data.provider !== 'smtp' && (
                        <Field
                            {...text('api_key')}
                            type="password"
                            label={t(`mail.form.apiKey.${data.provider}`)}
                            hint={keepsSecret(settings.has_api_key) ?? t(`mail.form.apiKeyHint.${data.provider}`)}
                            placeholder={storedSecret(settings.has_api_key)}
                            className="font-mono"
                            autoComplete="off"
                        />
                    )}

                    {data.provider === 'shipmail' && isStoredProvider && settings.is_test_key && (
                        <p
                            role="status"
                            className="rounded-lg border border-status-degraded/40 bg-status-degraded/10 px-4 py-3 text-sm"
                        >
                            {t('mail.form.testKey')}
                        </p>
                    )}

                    {data.provider === 'mailgun' && (
                        <div className="grid gap-4 sm:grid-cols-[minmax(0,1fr)_auto]">
                            <Field
                                {...text('domain')}
                                label={t('mail.form.domain')}
                                hint={t('mail.form.domainHint')}
                                placeholder="mg.example.com"
                                className="font-mono"
                            />
                            <div className="grid content-start gap-2">
                                <Label>{t('mail.form.region')}</Label>
                                <div>
                                    <Segmented<Region>
                                        label={t('mail.form.region')}
                                        value={data.region}
                                        options={regions}
                                        onChange={(value) => form.setData('region', value)}
                                    />
                                </div>
                                {errors.region && <p className="text-sm text-destructive">{errors.region}</p>}
                            </div>
                        </div>
                    )}
                </Section>

                <Section title={t('mail.form.sender')} description={t('mail.form.senderDescription')}>
                    <div className="grid gap-4 sm:grid-cols-2">
                        <Field
                            {...text('from_address')}
                            type="email"
                            label={t('mail.form.fromAddress')}
                            placeholder="status@example.com"
                            required
                        />
                        <Field {...text('from_name')} label={t('mail.form.fromName')} required />
                    </div>
                    <Field
                        {...text('reply_to')}
                        type="email"
                        label={t('mail.form.replyTo')}
                        hint={t('mail.form.replyToHint')}
                    />
                </Section>

                <div className="flex items-center justify-end gap-3">
                    {secondary}
                    <Button type="submit" disabled={form.processing}>
                        {submitLabel}
                    </Button>
                </div>
            </form>
            {after?.(form.isDirty)}
        </>
    );
}
