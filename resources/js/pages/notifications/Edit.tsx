import { router } from '@inertiajs/react';
import type { ReactNode } from 'react';

import { ChannelForm } from '@/components/channel-form';
import { ManagedByNotice } from '@/components/managed-by';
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
import type { BackupChoice, ChannelFormData, ManagedBy } from '@/types';

export default function Edit({
    channel,
    backups,
    managedBy,
}: {
    channel: ChannelFormData & { id: string };
    backups: BackupChoice[];
    managedBy: ManagedBy | null;
}) {
    return (
        <FormPage
            title={t('notifications.edit_.title')}
            managedBy={managedBy}
            back={{ href: '/notifications', label: t('notifications.back') }}
        >
            <div className="grid gap-6">
                <ChannelForm
                    key={channel.id}
                    channel={channel}
                    backups={backups}
                    submitLabel={t('notifications.edit_.submit')}
                />

                <section className="flex flex-wrap items-center justify-between gap-4 rounded-xl border bg-card p-5">
                    <div className="grid gap-1">
                        <h2 className="text-sm font-semibold">{t('notifications.danger.delete')}</h2>
                        <p className="text-sm text-muted-foreground">{t('notifications.danger.deleteDescription')}</p>
                    </div>
                    <AlertDialog>
                        <AlertDialogTrigger asChild>
                            <Button variant="destructive">{t('notifications.danger.delete')}</Button>
                        </AlertDialogTrigger>
                        <AlertDialogContent>
                            <AlertDialogHeader>
                                <AlertDialogTitle>
                                    {t('notifications.danger.confirmTitle', { name: channel.name })}
                                </AlertDialogTitle>
                                <AlertDialogDescription>
                                    {t('notifications.danger.confirmDescription')}
                                </AlertDialogDescription>
                            </AlertDialogHeader>
                            <ManagedByNotice managedBy={managedBy} />
                            <AlertDialogFooter>
                                <AlertDialogCancel>{t('notifications.cancel')}</AlertDialogCancel>
                                <AlertDialogAction onClick={() => router.delete(`/notifications/${channel.id}`)}>
                                    {t('notifications.danger.confirm')}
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
