import { router } from '@inertiajs/react';
import { Bell, BellOff, Pause, Pencil, Play, RefreshCw, Siren, Trash2, Wrench } from 'lucide-react';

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
} from '@/components/ui/alert-dialog';
import { DropdownMenuItem, DropdownMenuSeparator } from '@/components/ui/dropdown-menu';
import { t } from '@/lib/i18n';
import type { ServiceSummary } from '@/types/services';

export function togglePause(service: Pick<ServiceSummary, 'id' | 'paused'>) {
    router.visit(`/services/${service.id}/pause`, {
        method: service.paused ? 'delete' : 'post',
        preserveScroll: true,
    });
}

/** Keeps the messages about the service itself back; its checks and the alerts of its monitors go on. */
export function toggleMute(service: Pick<ServiceSummary, 'id' | 'muted_at'>) {
    router.visit(`/services/${service.id}/mute`, {
        method: service.muted_at ? 'delete' : 'post',
        preserveScroll: true,
    });
}

/** Checks every running monitor of the service right away; the results show up with the next live update. */
export function checkNow(service: Pick<ServiceSummary, 'id'>) {
    router.post(`/services/${service.id}/checks`, {}, { preserveScroll: true });
}

/** The form for a new maintenance window with the service's monitors already covered. */
export function maintenanceHref(service: Pick<ServiceSummary, 'roles'>): string {
    const ids = new Set(service.roles.flatMap((role) => role.monitors.map((monitor) => monitor.id)));

    return `/maintenance/create?monitors=${[...ids].join(',')}`;
}

/** What an admin can do with a service, as the items of a three-dot menu. */
export function ServiceMenuItems({
    service,
    onPage = false,
    onReport,
    onDelete,
}: {
    service: ServiceSummary;
    /** The service page has its own buttons for checking and editing. */
    onPage?: boolean;
    onReport: () => void;
    onDelete: () => void;
}) {
    return (
        <>
            {!onPage && (
                <>
                    <DropdownMenuItem disabled={service.paused} onSelect={() => checkNow(service)}>
                        <RefreshCw /> {t('services.checkNow')}
                    </DropdownMenuItem>
                    <DropdownMenuItem onSelect={() => router.visit(`/services/${service.id}/edit`)}>
                        <Pencil /> {t('services.edit')}
                    </DropdownMenuItem>
                </>
            )}
            <DropdownMenuItem onSelect={onReport}>
                <Siren /> {t('incidents.report.action')}
            </DropdownMenuItem>
            <DropdownMenuItem onSelect={() => router.visit(maintenanceHref(service))}>
                <Wrench /> {t('services.planMaintenance')}
            </DropdownMenuItem>
            <DropdownMenuItem onSelect={() => togglePause(service)}>
                {service.paused ? <Play /> : <Pause />}
                {t(service.paused ? 'services.resume' : 'services.pause')}
            </DropdownMenuItem>
            <DropdownMenuItem onSelect={() => toggleMute(service)}>
                {service.muted_at ? <Bell /> : <BellOff />}
                {t(service.muted_at ? 'services.unmute' : 'services.mute')}
            </DropdownMenuItem>
            <DropdownMenuSeparator />
            <DropdownMenuItem variant="destructive" onSelect={onDelete}>
                <Trash2 /> {t('services.delete.action')}
            </DropdownMenuItem>
        </>
    );
}

export function DeleteServiceDialog({
    service,
    open,
    onOpenChange,
}: {
    service: Pick<ServiceSummary, 'id' | 'name' | 'managed_by'>;
    open: boolean;
    onOpenChange: (open: boolean) => void;
}) {
    return (
        <AlertDialog open={open} onOpenChange={onOpenChange}>
            <AlertDialogContent>
                <AlertDialogHeader>
                    <AlertDialogTitle>{t('services.delete.title', { name: service.name })}</AlertDialogTitle>
                    <AlertDialogDescription>{t('services.delete.description')}</AlertDialogDescription>
                </AlertDialogHeader>
                <ManagedByNotice managedBy={service.managed_by} />
                <AlertDialogFooter>
                    <AlertDialogCancel>{t('monitors.cancel')}</AlertDialogCancel>
                    <AlertDialogAction onClick={() => router.delete(`/services/${service.id}`)}>
                        {t('services.delete.confirm')}
                    </AlertDialogAction>
                </AlertDialogFooter>
            </AlertDialogContent>
        </AlertDialog>
    );
}
