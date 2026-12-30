import { router, useForm } from '@inertiajs/react';
import type { FormEvent } from 'react';

import { CopyField } from '@/components/copy-field';
import { Field } from '@/components/field';
import { Section } from '@/components/section';
import { Time } from '@/components/time';
import { Button } from '@/components/ui/button';
import { t } from '@/lib/i18n';

type Provider = 'shipmail' | 'mailersend';

export interface MailWebhook {
    provider: Provider;
    address: string;
    is_connected: boolean;
    last_received_at: string | null;
}

const events: Record<Provider, string[]> = {
    shipmail: ['message.sent', 'message.delayed', 'message.delivered', 'message.bounced', 'message.complained'],
    mailersend: [
        'activity.sent',
        'activity.delivered',
        'activity.soft_bounced',
        'activity.hard_bounced',
        'activity.spam_complaint',
    ],
};

/** Connects the providers that report on emails: the one in use, and one used before whose reports still come in. */
export function MailWebhooks({ webhooks, active }: { webhooks: MailWebhook[]; active: string | null }) {
    return webhooks
        .filter((webhook) => webhook.provider === active || webhook.is_connected)
        .map((webhook) => <Webhook key={webhook.provider} webhook={webhook} />);
}

function Webhook({ webhook }: { webhook: MailWebhook }) {
    const provider = t(`mail.provider.${webhook.provider}`);
    const action = `/settings/mail/webhooks/${webhook.provider}`;
    const form = useForm({ signing_secret: '' });

    function submit(event: FormEvent) {
        event.preventDefault();
        form.put(action, { preserveScroll: true, onSuccess: () => form.reset() });
    }

    return (
        <Section
            title={`${t('mail.webhooks.title')} · ${provider}`}
            description={t('mail.webhooks.description', { provider })}
        >
            {webhook.is_connected && (
                <p role="status" className="flex flex-wrap items-center gap-x-2 text-sm">
                    <span className="size-1.5 rounded-full bg-status-up" aria-hidden="true" />
                    <span className="font-medium">{t('mail.webhooks.connected')}</span>
                    <span className="text-muted-foreground">
                        {webhook.last_received_at ? (
                            <Time value={webhook.last_received_at} format="relative">
                                {(time) => t('mail.webhooks.lastReceived', { time })}
                            </Time>
                        ) : (
                            t('mail.webhooks.noneReceived')
                        )}
                    </span>
                </p>
            )}

            <div className="grid gap-2">
                <h3 className="text-sm font-medium">{t('mail.webhooks.address', { provider })}</h3>
                <CopyField value={webhook.address} label={t('mail.webhooks.copyAddress')} />
            </div>

            <div className="grid gap-2">
                <h3 className="text-sm font-medium">{t('mail.webhooks.events')}</h3>
                <ul className="flex flex-wrap gap-1.5">
                    {events[webhook.provider].map((event) => (
                        <li key={event} className="rounded-md bg-accent px-2 py-0.5 font-mono text-xs">
                            {event}
                        </li>
                    ))}
                </ul>
            </div>

            <form onSubmit={submit} className="grid gap-4">
                <Field
                    name="signing_secret"
                    type="password"
                    label={t('mail.webhooks.secret')}
                    hint={t(webhook.is_connected ? 'mail.webhooks.keepSecret' : 'mail.webhooks.secretHint', {
                        provider,
                    })}
                    value={form.data.signing_secret}
                    error={form.errors.signing_secret}
                    onChange={(event) => form.setData('signing_secret', event.target.value)}
                    className="font-mono"
                    autoComplete="off"
                    required
                />
                <div className="flex justify-end gap-3">
                    {webhook.is_connected && (
                        <Button
                            type="button"
                            variant="ghost"
                            onClick={() => router.delete(action, { preserveScroll: true })}
                        >
                            {t('mail.webhooks.remove')}
                        </Button>
                    )}
                    <Button type="submit" variant="outline" disabled={form.processing}>
                        {t(webhook.is_connected ? 'mail.webhooks.replace' : 'mail.webhooks.save')}
                    </Button>
                </div>
            </form>
        </Section>
    );
}
