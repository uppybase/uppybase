import type { ReactNode } from 'react';

import { ChannelForm } from '@/components/channel-form';
import { AppLayout } from '@/layouts/app-layout';
import { FormPage } from '@/layouts/form-page';
import { t } from '@/lib/i18n';
import type { BackupChoice, ChannelFormData } from '@/types';

export default function Create({ channel, backups }: { channel: ChannelFormData; backups: BackupChoice[] }) {
    return (
        <FormPage
            title={t('notifications.create.title')}
            back={{ href: '/notifications', label: t('notifications.back') }}
        >
            <ChannelForm channel={channel} backups={backups} submitLabel={t('notifications.create.submit')} />
        </FormPage>
    );
}

Create.layout = (page: ReactNode) => <AppLayout>{page}</AppLayout>;
