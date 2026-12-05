import { router, useForm } from '@inertiajs/react';
import { useState, type FormEvent, type ReactNode } from 'react';

import { Field } from '@/components/field';
import { Section } from '@/components/section';
import { Segmented } from '@/components/segmented';
import {
    AlertDialog,
    AlertDialogAction,
    AlertDialogCancel,
    AlertDialogContent,
    AlertDialogDescription,
    AlertDialogFooter,
    AlertDialogHeader,
    AlertDialogTitle,
    AlertDialogTrigger,
} from '@/components/ui/alert-dialog';
import { Button } from '@/components/ui/button';
import { Label } from '@/components/ui/label';
import { AppLayout } from '@/layouts/app-layout';
import { SettingsLayout } from '@/layouts/settings-layout';
import { keepErrorsInView } from '@/lib/form';
import { t } from '@/lib/i18n';
import { cn } from '@/lib/utils';

const providers = ['smtp', 'resend', 'postmark', 'mailersend', 'mailgun'] as const;

type Provider = (typeof providers)[number];
type Encryption = 'tls' | 'starttls' | 'none';
type Region = 'us' | 'eu';

interface MailSettings {
    provider: Provider;
    from_address: string;
    from_name: string | null;
    host?: string | null;
    port?: number | null;
    encryption?: Encryption | null;
    username?: string | null;
    domain?: string | null;
    region?: Region | null;
    /** Secrets stay on the server; these only say whether one is stored. */
    has_password?: boolean;
    has_api_key?: boolean;
}

interface Props {
    settings: MailSettings;
    /** Whether the settings come from the app, rather than from `.env`. */
    stored: boolean;
    env_mailer: string;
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

export default function Mail({ settings, stored, env_mailer }: Props) {
    const [testing, setTesting] = useState(false);
    const form = useForm({
        provider: settings.provider,
        from_address: settings.from_address,
        from_name: settings.from_name ?? '',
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

    function submit(event: FormEvent) {
        event.preventDefault();

        // Only the chosen provider's fields go along, so a leftover value from another provider can't block saving.
        form.transform((data) => ({
            provider: data.provider,
            from_address: data.from_address,
            from_name: data.from_name,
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
        form.put('/settings/mail', { ...keepErrorsInView, onSuccess: () => form.reset('password', 'api_key') });
    }

    function sendTest() {
        router.post(
            '/settings/mail/test',
            {},
            { preserveScroll: true, onStart: () => setTesting(true), onFinish: () => setTesting(false) },
        );
    }

    const text = (
        name: 'from_address' | 'from_name' | 'host' | 'port' | 'username' | 'password' | 'api_key' | 'domain',
    ) => ({
        name,
        value: data[name],
        error: errors[name],
        onChange: (event: { target: { value: string } }) => form.setData(name, event.target.value),
    });

    return (
        <SettingsLayout title={t('mail.title')} description={t('mail.description')}>
            <p role="status" className="rounded-lg border bg-card px-4 py-3 text-sm text-muted-foreground">
                {stored
                    ? t('mail.source.app')
                    : t(env_mailer === 'log' ? 'mail.source.envLog' : 'mail.source.env', { mailer: env_mailer })}
            </p>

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
                                <span className="text-sm font-medium">{t(`mail.provider.${provider}`)}</span>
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
                            className="font-mono"
                            autoComplete="off"
                        />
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
                </Section>

                <div className="flex items-center justify-end">
                    <Button type="submit" disabled={form.processing}>
                        {t('mail.form.save')}
                    </Button>
                </div>
            </form>

            <section className="flex flex-wrap items-center justify-between gap-4 rounded-xl border bg-card p-5">
                <div className="grid gap-1">
                    <h2 className="text-sm font-semibold">{t('mail.test.title')}</h2>
                    <p className="text-sm text-muted-foreground">
                        {t(form.isDirty ? 'mail.test.descriptionUnsaved' : 'mail.test.description')}
                    </p>
                </div>
                <Button variant="outline" onClick={sendTest} disabled={testing}>
                    {t('mail.test.send')}
                </Button>
            </section>

            {stored && (
                <section className="flex flex-wrap items-center justify-between gap-4 rounded-xl border bg-card p-5">
                    <div className="grid gap-1">
                        <h2 className="text-sm font-semibold">{t('mail.remove.title')}</h2>
                        <p className="text-sm text-muted-foreground">
                            {t('mail.remove.description', { mailer: env_mailer })}
                        </p>
                    </div>
                    <AlertDialog>
                        <AlertDialogTrigger asChild>
                            <Button variant="destructive">{t('mail.remove.title')}</Button>
                        </AlertDialogTrigger>
                        <AlertDialogContent>
                            <AlertDialogHeader>
                                <AlertDialogTitle>{t('mail.remove.confirmTitle')}</AlertDialogTitle>
                                <AlertDialogDescription>
                                    {t('mail.remove.confirmDescription', { mailer: env_mailer })}
                                </AlertDialogDescription>
                            </AlertDialogHeader>
                            <AlertDialogFooter>
                                <AlertDialogCancel>{t('mail.remove.cancel')}</AlertDialogCancel>
                                <AlertDialogAction onClick={() => router.delete('/settings/mail')}>
                                    {t('mail.remove.confirm')}
                                </AlertDialogAction>
                            </AlertDialogFooter>
                        </AlertDialogContent>
                    </AlertDialog>
                </section>
            )}
        </SettingsLayout>
    );
}

Mail.layout = (page: ReactNode) => <AppLayout>{page}</AppLayout>;
