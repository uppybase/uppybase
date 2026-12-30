import { router } from '@inertiajs/react';
import type { ReactNode } from 'react';

import { MaintenanceWindowForm } from '@/components/maintenance-window-form';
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
import type { MonitorOption } from '@/types';
import type { LabelOptions, MaintenanceWindowData } from '@/types/maintenance';

interface Props {
    window: MaintenanceWindowData & { id: string };
    monitors: MonitorOption[];
    labels: LabelOptions;
}

export default function Edit({ window, monitors, labels }: Props) {
    return (
        <FormPage title={t('maintenance.edit_.title')} back={{ href: '/maintenance', label: t('maintenance.back') }}>
            <div className="grid gap-6">
                <MaintenanceWindowForm
                    key={window.id}
                    window={window}
                    monitors={monitors}
                    labels={labels}
                    submitLabel={t('maintenance.edit_.submit')}
                />

                <section className="flex flex-wrap items-center justify-between gap-4 rounded-xl border bg-card p-5">
                    <div className="grid gap-1">
                        <h2 className="text-sm font-semibold">{t('maintenance.danger.delete')}</h2>
                        <p className="text-sm text-muted-foreground">{t('maintenance.danger.deleteDescription')}</p>
                    </div>
                    <AlertDialog>
                        <AlertDialogTrigger asChild>
                            <Button variant="destructive">{t('maintenance.danger.delete')}</Button>
                        </AlertDialogTrigger>
                        <AlertDialogContent>
                            <AlertDialogHeader>
                                <AlertDialogTitle>
                                    {t('maintenance.danger.confirmTitle', { name: window.title })}
                                </AlertDialogTitle>
                                <AlertDialogDescription>
                                    {t('maintenance.danger.confirmDescription')}
                                </AlertDialogDescription>
                            </AlertDialogHeader>
                            <AlertDialogFooter>
                                <AlertDialogCancel>{t('maintenance.cancel')}</AlertDialogCancel>
                                <AlertDialogAction onClick={() => router.delete(`/maintenance/${window.id}`)}>
                                    {t('maintenance.danger.confirm')}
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
