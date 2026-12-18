import type { ReactNode } from 'react';

import { ServiceForm } from '@/components/service-form';
import { AppLayout } from '@/layouts/app-layout';
import { FormPage } from '@/layouts/form-page';
import { t } from '@/lib/i18n';
import type { MonitorGroup } from '@/types';
import type { KindOption, ServiceData, ServiceMonitorOption, ServiceOption } from '@/types/services';

interface Props {
    service: ServiceData;
    monitors: ServiceMonitorOption[];
    services: ServiceOption[];
    groupOptions: MonitorGroup[];
    kinds: KindOption[];
}

export default function Create({ service, monitors, services, groupOptions, kinds }: Props) {
    return (
        <FormPage title={t('services.create.title')} back={{ href: '/services', label: t('services.back') }}>
            <ServiceForm
                service={service}
                monitors={monitors}
                services={services}
                groupOptions={groupOptions}
                kinds={kinds}
                submitLabel={t('services.create.submit')}
            />
        </FormPage>
    );
}

Create.layout = (page: ReactNode) => <AppLayout>{page}</AppLayout>;
