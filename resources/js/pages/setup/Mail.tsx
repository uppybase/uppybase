import { Head, Link } from '@inertiajs/react';

import { MailForm, type MailSettings } from '@/components/mail-form';
import { Button } from '@/components/ui/button';
import { AuthLayout } from '@/layouts/auth-layout';
import { t } from '@/lib/i18n';

interface Props {
    settings: MailSettings;
    stored: boolean;
}

export default function Mail({ settings, stored }: Props) {
    return (
        <AuthLayout title={t('auth.setupMail.title')} description={t('auth.setupMail.description')} wide>
            <Head title={t('auth.setupMail.title')} />
            <MailForm
                settings={settings}
                stored={stored}
                action="/setup/mail"
                submitLabel={t('auth.setupMail.submit')}
                secondary={
                    <Button variant="ghost" asChild>
                        <Link href="/setup/backups">{t('auth.setupMail.skip')}</Link>
                    </Button>
                }
            />
        </AuthLayout>
    );
}
