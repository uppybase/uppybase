import { router } from '@inertiajs/react';
import { useState, type ReactNode } from 'react';

import { MailWebhooks, type MailWebhook } from '@/components/mail-webhooks';
import { MailForm, type MailSettings } from '@/components/mail-form';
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
import { AppLayout } from '@/layouts/app-layout';
import { SettingsLayout } from '@/layouts/settings-layout';
import { t } from '@/lib/i18n';

interface Props {
    settings: MailSettings;
    /** Whether the settings come from the app, rather than from `.env`. */
    stored: boolean;
    env_mailer: string;
    webhooks: MailWebhook[];
}

export default function Mail({ settings, stored, env_mailer, webhooks }: Props) {
    const [testing, setTesting] = useState(false);

    function sendTest() {
        router.post(
            '/settings/mail/test',
            {},
            { preserveScroll: true, onStart: () => setTesting(true), onFinish: () => setTesting(false) },
        );
    }

    return (
        <SettingsLayout title={t('mail.title')} description={t('mail.description')}>
            <p role="status" className="rounded-lg border bg-card px-4 py-3 text-sm text-muted-foreground">
                {stored
                    ? t('mail.source.app')
                    : t(env_mailer === 'log' ? 'mail.source.envLog' : 'mail.source.env', { mailer: env_mailer })}
            </p>

            <MailForm
                settings={settings}
                stored={stored}
                action="/settings/mail"
                submitLabel={t('mail.form.save')}
                after={(isDirty) => (
                    <section className="flex flex-wrap items-center justify-between gap-4 rounded-xl border bg-card p-5">
                        <div className="grid gap-1">
                            <h2 className="text-sm font-semibold">{t('mail.test.title')}</h2>
                            <p className="text-sm text-muted-foreground">
                                {t(isDirty ? 'mail.test.descriptionUnsaved' : 'mail.test.description')}
                            </p>
                        </div>
                        <Button variant="outline" onClick={sendTest} disabled={testing}>
                            {t('mail.test.send')}
                        </Button>
                    </section>
                )}
            />

            <MailWebhooks webhooks={webhooks} active={stored ? settings.provider : null} />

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
