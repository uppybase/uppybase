import { router } from '@inertiajs/react';
import { Copy, ExternalLink, Eye, MoreHorizontal, Pause, Pencil, Play, RefreshCw, Trash2 } from 'lucide-react';
import { useState } from 'react';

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
import { Button } from '@/components/ui/button';
import {
    DropdownMenu,
    DropdownMenuContent,
    DropdownMenuItem,
    DropdownMenuSeparator,
    DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { t } from '@/lib/i18n';
import type { ManagedBy, MonitorSummary } from '@/types';

type Monitor = Pick<MonitorSummary, 'id' | 'name' | 'kind' | 'target' | 'paused'> & { managed_by: ManagedBy | null };

export function togglePause(monitor: Pick<MonitorSummary, 'id' | 'paused'>) {
    router.visit(`/monitors/${monitor.id}/pause`, {
        method: monitor.paused ? 'delete' : 'post',
        preserveScroll: true,
    });
}

/** Runs a check right away, on top of the schedule; the result shows up with the next live update. */
export function checkNow(monitor: Pick<MonitorSummary, 'id'>) {
    router.post(`/monitors/${monitor.id}/checks`, {}, { preserveScroll: true });
}

/** A new monitor, filled in like this one. */
export function duplicateHref(monitor: Pick<MonitorSummary, 'id'>): string {
    return `/monitors/create?from=${monitor.id}`;
}

/** Where an HTTP monitor points, for opening the site itself; other kinds have nothing a browser can open. */
export function visitUrl(monitor: Pick<MonitorSummary, 'kind' | 'target'>): string | null {
    return monitor.kind === 'http' && monitor.target && /^https?:\/\//i.test(monitor.target) ? monitor.target : null;
}

/** The three-dot menu at the end of an overview row. It stays out of sight until the row is hovered or focused. */
export function MonitorRowActions({
    monitor,
    isAdmin,
    className,
}: {
    monitor: Monitor;
    isAdmin: boolean;
    className?: string;
}) {
    const [isDeleting, setIsDeleting] = useState(false);
    const url = `/monitors/${monitor.id}`;
    const site = visitUrl(monitor);

    return (
        <>
            <DropdownMenu>
                <DropdownMenuTrigger asChild>
                    <Button
                        variant="ghost"
                        size="icon-sm"
                        aria-label={t('monitors.row.actions', { name: monitor.name })}
                        className={className}
                    >
                        <MoreHorizontal />
                    </Button>
                </DropdownMenuTrigger>
                <DropdownMenuContent align="end" className="min-w-44">
                    <DropdownMenuItem onSelect={() => router.visit(url)}>
                        <Eye /> {t('monitors.row.open')}
                    </DropdownMenuItem>
                    {site && (
                        <DropdownMenuItem asChild>
                            <a href={site} target="_blank" rel="noreferrer noopener">
                                <ExternalLink /> {t('monitors.row.visit')}
                            </a>
                        </DropdownMenuItem>
                    )}
                    {isAdmin && (
                        <>
                            <DropdownMenuSeparator />
                            {monitor.kind !== 'push' && (
                                <DropdownMenuItem disabled={monitor.paused} onSelect={() => checkNow(monitor)}>
                                    <RefreshCw /> {t('monitors.row.checkNow')}
                                </DropdownMenuItem>
                            )}
                            <DropdownMenuItem onSelect={() => router.visit(`${url}/edit`)}>
                                <Pencil /> {t('monitors.row.edit')}
                            </DropdownMenuItem>
                            <DropdownMenuItem onSelect={() => router.visit(duplicateHref(monitor))}>
                                <Copy /> {t('monitors.row.duplicate')}
                            </DropdownMenuItem>
                            <DropdownMenuItem onSelect={() => togglePause(monitor)}>
                                {monitor.paused ? <Play /> : <Pause />}
                                {t(monitor.paused ? 'monitors.row.resume' : 'monitors.row.pause')}
                            </DropdownMenuItem>
                            <DropdownMenuSeparator />
                            <DropdownMenuItem variant="destructive" onSelect={() => setIsDeleting(true)}>
                                <Trash2 /> {t('monitors.row.delete')}
                            </DropdownMenuItem>
                        </>
                    )}
                </DropdownMenuContent>
            </DropdownMenu>
            {isAdmin && <DeleteMonitorDialog monitor={monitor} open={isDeleting} onOpenChange={setIsDeleting} />}
        </>
    );
}

export function DeleteMonitorDialog({
    monitor,
    open,
    onOpenChange,
}: {
    monitor: Pick<MonitorSummary, 'id' | 'name'> & { managed_by: ManagedBy | null };
    open: boolean;
    onOpenChange: (open: boolean) => void;
}) {
    return (
        <AlertDialog open={open} onOpenChange={onOpenChange}>
            <AlertDialogContent>
                <AlertDialogHeader>
                    <AlertDialogTitle>{t('monitors.danger.confirmTitle', { name: monitor.name })}</AlertDialogTitle>
                    <AlertDialogDescription>{t('monitors.danger.confirmDescription')}</AlertDialogDescription>
                </AlertDialogHeader>
                <ManagedByNotice managedBy={monitor.managed_by} />
                <AlertDialogFooter>
                    <AlertDialogCancel>{t('monitors.cancel')}</AlertDialogCancel>
                    <AlertDialogAction
                        onClick={() => router.delete(`/monitors/${monitor.id}`, { preserveScroll: true })}
                    >
                        {t('monitors.danger.confirm')}
                    </AlertDialogAction>
                </AlertDialogFooter>
            </AlertDialogContent>
        </AlertDialog>
    );
}
