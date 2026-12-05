import { Head, Link } from '@inertiajs/react';

import { BackupSettingsForm } from '@/components/backup-settings-form';
import { Button } from '@/components/ui/button';
import { AuthLayout } from '@/layouts/auth-layout';
import { t } from '@/lib/i18n';
import type { BackupSettings } from '@/types/backups';

export default function Backups({ settings }: { settings: BackupSettings }) {
    return (
        <AuthLayout title={t('auth.setupBackups.title')} description={t('auth.setupBackups.description')} wide>
            <Head title={t('auth.setupBackups.title')} />
            <BackupSettingsForm
                settings={settings}
                action="/setup/backups"
                submitLabel={t('auth.setupBackups.submit')}
                secondary={
                    <Button variant="ghost" asChild>
                        <Link href="/">{t('auth.setupBackups.skip')}</Link>
                    </Button>
                }
            />
        </AuthLayout>
    );
}
