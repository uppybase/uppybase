import { Link, router } from '@inertiajs/react';
import type { ReactNode } from 'react';

import { Announcements } from '@/components/announcements';
import { ManagedByNotice } from '@/components/managed-by';
import { StatusBadges } from '@/components/status-badges';
import { StatusPageForm } from '@/components/status-page-form';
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
import type {
    Announcement,
    ManagedBy,
    MonitorOption,
    PageServiceOption,
    StatusBadges as Badges,
    StatusPageFormData,
} from '@/types';

interface Props {
    page: StatusPageFormData & { id: string };
    monitors: MonitorOption[];
    services: PageServiceOption[];
    app_host: string;
    mail_configured: boolean;
    /** How many confirmed their address. */
    subscribers: number;
    announcements: Announcement[];
    badges: Badges;
    managedBy: ManagedBy | null;
}

export default function Edit({
    page,
    monitors,
    services,
    app_host,
    mail_configured,
    subscribers,
    announcements,
    badges,
    managedBy,
}: Props) {
    return (
        <FormPage
            title={t('statusPages.edit_.title')}
            managedBy={managedBy}
            back={{ href: '/status-pages', label: t('statusPages.back') }}
        >
            <div className="grid gap-6">
                <StatusPageForm
                    key={page.id}
                    page={page}
                    monitors={monitors}
                    services={services}
                    appHost={app_host}
                    mailConfigured={mail_configured}
                    submitLabel={t('statusPages.edit_.submit')}
                />

                {(page.subscriptions_enabled || subscribers > 0) && (
                    <section className="flex flex-wrap items-center justify-between gap-4 rounded-xl border bg-card p-5">
                        <div className="grid gap-1">
                            <h2 className="text-sm font-semibold">
                                {t(
                                    subscribers === 1 ? 'statusPages.subscribers.one' : 'statusPages.subscribers.count',
                                    { count: subscribers },
                                )}
                            </h2>
                            <p className="text-sm text-muted-foreground">{t('statusPages.subscribers.hint')}</p>
                        </div>
                        <Button asChild variant="outline">
                            <Link href={`/status-pages/${page.id}/subscribers`}>
                                {t('statusPages.subscribers.manage')}
                            </Link>
                        </Button>
                    </section>
                )}

                <Announcements
                    pageId={page.id}
                    announcements={announcements}
                    reach={page.published && page.subscriptions_enabled && mail_configured ? subscribers : 0}
                />

                <StatusBadges badges={badges} published={page.published} />

                <section className="flex flex-wrap items-center justify-between gap-4 rounded-xl border bg-card p-5">
                    <div className="grid gap-1">
                        <h2 className="text-sm font-semibold">{t('statusPages.danger.delete')}</h2>
                        <p className="text-sm text-muted-foreground">{t('statusPages.danger.deleteDescription')}</p>
                    </div>
                    <AlertDialog>
                        <AlertDialogTrigger asChild>
                            <Button variant="destructive">{t('statusPages.danger.delete')}</Button>
                        </AlertDialogTrigger>
                        <AlertDialogContent>
                            <AlertDialogHeader>
                                <AlertDialogTitle>
                                    {t('statusPages.danger.confirmTitle', { name: page.name })}
                                </AlertDialogTitle>
                                <AlertDialogDescription>
                                    {t('statusPages.danger.confirmDescription')}
                                </AlertDialogDescription>
                            </AlertDialogHeader>
                            <ManagedByNotice managedBy={managedBy} />
                            <AlertDialogFooter>
                                <AlertDialogCancel>{t('statusPages.cancel')}</AlertDialogCancel>
                                <AlertDialogAction onClick={() => router.delete(`/status-pages/${page.id}`)}>
                                    {t('statusPages.danger.confirm')}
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
