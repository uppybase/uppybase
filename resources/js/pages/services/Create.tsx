import type { ReactNode } from 'react';

import { ServiceForm } from '@/components/service-form';
import { TriangleAlert } from 'lucide-react';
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
    /** How many monitors were picked on the overview, and how many of those belong to a service already. */
    picked: { count: number; taken: number };
}

export default function Create({ service, monitors, services, groupOptions, kinds, picked }: Props) {
    return (
        <FormPage title={t('services.create.title')} back={{ href: '/services', label: t('services.back') }}>
            {picked.taken > 0 && (
                <p
                    role="status"
                    className="mb-6 flex items-start gap-2 rounded-xl border border-status-degraded/40 bg-status-degraded/10 px-4 py-3 text-sm"
                >
                    <TriangleAlert className="mt-0.5 size-4 shrink-0 text-status-degraded" />
                    {t(
                        `services.picked.${picked.count === 1 ? 'one' : picked.taken === picked.count ? 'all' : 'some'}`,
                        { taken: picked.taken, count: picked.count, left: picked.count - picked.taken },
                    )}
                </p>
            )}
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
