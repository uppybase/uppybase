import type { ReactNode } from 'react';

import { StatusPageForm } from '@/components/status-page-form';
import { AppLayout } from '@/layouts/app-layout';
import { FormPage } from '@/layouts/form-page';
import { t } from '@/lib/i18n';
import type { MonitorOption, PageServiceOption, StatusPageFormData } from '@/types';

interface Props {
    page: StatusPageFormData;
    monitors: MonitorOption[];
    services: PageServiceOption[];
    app_host: string;
}

export default function Create({ page, monitors, services, app_host }: Props) {
    return (
        <FormPage title={t('statusPages.create.title')} back={{ href: '/status-pages', label: t('statusPages.back') }}>
            <StatusPageForm
                page={page}
                monitors={monitors}
                services={services}
                appHost={app_host}
                submitLabel={t('statusPages.create.submit')}
            />
        </FormPage>
    );
}

Create.layout = (page: ReactNode) => <AppLayout>{page}</AppLayout>;
