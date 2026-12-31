import { router } from '@inertiajs/react';
import type { ReactNode } from 'react';

import { ManagedByNotice } from '@/components/managed-by';
import { ServiceForm } from '@/components/service-form';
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
import { FormPage } from '@/layouts/form-page';
import { t } from '@/lib/i18n';
import type { ManagedBy, MonitorGroup } from '@/types';
import type { KindOption, ServiceData, ServiceMonitorOption, ServiceOption } from '@/types/services';

interface Props {
    service: ServiceData & { id: string };
    monitors: ServiceMonitorOption[];
    services: ServiceOption[];
    groupOptions: MonitorGroup[];
    kinds: KindOption[];
    managedBy: ManagedBy | null;
}

export default function Edit({ service, monitors, services, groupOptions, kinds, managedBy }: Props) {
    return (
        <FormPage
            title={t('services.edit_.title')}
            managedBy={managedBy}
            back={{ href: `/services/${service.id}`, label: service.name }}
        >
            <div className="grid gap-6">
                <ServiceForm
                    key={service.id}
                    service={service}
                    monitors={monitors}
                    services={services}
                    groupOptions={groupOptions}
                    kinds={kinds}
                    submitLabel={t('services.edit_.submit')}
                />

                <section className="flex flex-wrap items-center justify-between gap-4 rounded-xl border bg-card p-5">
                    <div className="grid gap-1">
                        <h2 className="text-sm font-semibold">{t('services.danger.delete')}</h2>
                        <p className="text-sm text-muted-foreground">{t('services.danger.deleteDescription')}</p>
                    </div>
                    <AlertDialog>
                        <AlertDialogTrigger asChild>
                            <Button variant="destructive">{t('services.danger.delete')}</Button>
                        </AlertDialogTrigger>
                        <AlertDialogContent>
                            <AlertDialogHeader>
                                <AlertDialogTitle>
                                    {t('services.danger.confirmTitle', { name: service.name })}
                                </AlertDialogTitle>
                                <AlertDialogDescription>
                                    {t('services.danger.confirmDescription')}
                                </AlertDialogDescription>
                            </AlertDialogHeader>
                            <ManagedByNotice managedBy={managedBy} />
                            <AlertDialogFooter>
                                <AlertDialogCancel>{t('services.cancel')}</AlertDialogCancel>
                                <AlertDialogAction onClick={() => router.delete(`/services/${service.id}`)}>
                                    {t('services.danger.confirm')}
                                </AlertDialogAction>
                            </AlertDialogFooter>
                        </AlertDialogContent>
                    </AlertDialog>
                </section>
            </div>
        </FormPage>
    );
}

Edit.layout = (page: ReactNode) => <AppLayout>{page}</AppLayout>;
