import { router, useForm } from '@inertiajs/react';
import { useState, type FormEvent } from 'react';

import { NotifySubscribers } from '@/components/notify-subscribers';
import { Segmented } from '@/components/segmented';
import { TextAreaField } from '@/components/text-area-field';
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
import { Checkbox } from '@/components/ui/checkbox';
import {
    Dialog,
    DialogContent,
    DialogDescription,
    DialogFooter,
    DialogHeader,
    DialogTitle,
} from '@/components/ui/dialog';
import { Label } from '@/components/ui/label';
import { t } from '@/lib/i18n';
import type { ReportedStatus } from '@/types';

const statuses = (['degraded', 'down'] as const).map((value) => ({
    value,
    label: t(`incidents.report.statuses.${value}`),
}));

/** Opens an incident for trouble at a service that its monitors do not see. */
export function ReportIncidentDialog({
    service,
    reach,
    open,
    onOpenChange,
}: {
    service: { id: string; name: string; muted_at: string | null };
    /** How many subscribers of status pages an email about the service would reach. */
    reach: number;
    open: boolean;
    onOpenChange: (open: boolean) => void;
}) {
    const form = useForm<{ status: ReportedStatus; reason: string; public: boolean; notify_subscribers: boolean }>({
        status: 'degraded',
        reason: '',
        public: false,
        notify_subscribers: false,
    });
    const { data, errors } = form;

    function submit(event: FormEvent) {
        event.preventDefault();
        // Only what visitors may read goes out, so a tick from before that was switched off does not count.
        form.transform((data) => ({ ...data, notify_subscribers: data.public && data.notify_subscribers }));
        form.post(`/services/${service.id}/incidents`);
    }

    return (
        <Dialog open={open} onOpenChange={onOpenChange}>
            <DialogContent>
                <DialogHeader>
                    <DialogTitle>{t('incidents.report.title', { name: service.name })}</DialogTitle>
                    <DialogDescription>{t('incidents.report.description')}</DialogDescription>
                    {service.muted_at && <p className="text-sm text-status-degraded">{t('incidents.report.muted')}</p>}
                </DialogHeader>
                <form onSubmit={submit} className="grid gap-5">
                    <div className="grid gap-2">
                        <Label>{t('incidents.report.status')}</Label>
                        <Segmented<ReportedStatus>
                            label={t('incidents.report.status')}
                            value={data.status}
                            options={statuses}
                            onChange={(status) => form.setData('status', status)}
                        />
                        <p className="text-sm text-muted-foreground">
                            {t(`incidents.report.statusHints.${data.status}`)}
                        </p>
                        {errors.status && <p className="text-sm text-destructive">{errors.status}</p>}
                    </div>
                    <TextAreaField
                        name="incident-reason"
                        label={t('incidents.report.reason')}
                        placeholder={t('incidents.report.reasonPlaceholder')}
                        value={data.reason}
                        error={errors.reason}
                        rows={2}
                        maxLength={255}
                        onChange={(event) => form.setData('reason', event.target.value)}
                    />
                    <PublicChoice checked={data.public} onChange={(checked) => form.setData('public', checked)} />
                    {data.public && reach > 0 && (
                        <NotifySubscribers
                            count={reach}
                            checked={data.notify_subscribers}
                            onChange={(checked) => form.setData('notify_subscribers', checked)}
                        />
                    )}
                    <DialogFooter>
                        <Button type="button" variant="ghost" onClick={() => onOpenChange(false)}>
                            {t('monitors.cancel')}
                        </Button>
                        <Button type="submit" disabled={form.processing}>
                            {t('incidents.report.submit')}
                        </Button>
                    </DialogFooter>
                </form>
            </DialogContent>
        </Dialog>
    );
}

/** Adds something to the story of an open incident at a service. */
export function IncidentUpdateForm({ incidentId, reach }: { incidentId: string; reach: number }) {
    const form = useForm({ body: '', public: false, notify_subscribers: false });

    function submit(event: FormEvent) {
        event.preventDefault();
        form.transform((data) => ({ ...data, notify_subscribers: data.public && data.notify_subscribers }));
        form.post(`/incidents/${incidentId}/updates`, { preserveScroll: true, onSuccess: () => form.reset() });
    }

    return (
        <form onSubmit={submit} className="mt-3 grid gap-4 rounded-xl border bg-card px-5 py-4">
            <TextAreaField
                name="incident-update"
                label={t('incidents.updates.label')}
                placeholder={t('incidents.updates.placeholder')}
                value={form.data.body}
                error={form.errors.body}
                rows={3}
                onChange={(event) => form.setData('body', event.target.value)}
            />
            <div className="flex flex-wrap items-end justify-between gap-3">
                <div className="grid gap-3">
                    <PublicChoice checked={form.data.public} onChange={(checked) => form.setData('public', checked)} />
                    {form.data.public && reach > 0 && (
                        <NotifySubscribers
                            count={reach}
                            checked={form.data.notify_subscribers}
                            onChange={(checked) => form.setData('notify_subscribers', checked)}
                        />
                    )}
                </div>
                <Button type="submit" variant="outline" disabled={form.processing}>
                    {t('incidents.updates.post')}
                </Button>
            </div>
        </form>
    );
}

function PublicChoice({ checked, onChange }: { checked: boolean; onChange: (checked: boolean) => void }) {
    return (
        <label className="flex cursor-pointer items-start gap-3">
            <Checkbox className="mt-0.5" checked={checked} onCheckedChange={(next) => onChange(next === true)} />
            <span className="grid gap-0.5">
                <span className="text-sm font-medium">{t('incidents.updates.public')}</span>
                <span className="text-xs text-muted-foreground">{t('incidents.updates.publicHint')}</span>
            </span>
        </label>
    );
}

export function CloseIncident({ incidentId }: { incidentId: string }) {
    const [isOpen, setIsOpen] = useState(false);

    return (
        <>
            <Button size="sm" onClick={() => setIsOpen(true)}>
                {t('incidents.close.action')}
            </Button>
            <AlertDialog open={isOpen} onOpenChange={setIsOpen}>
                <AlertDialogContent>
                    <AlertDialogHeader>
                        <AlertDialogTitle>{t('incidents.close.title')}</AlertDialogTitle>
                        <AlertDialogDescription>{t('incidents.close.description')}</AlertDialogDescription>
                    </AlertDialogHeader>
                    <AlertDialogFooter>
                        <AlertDialogCancel>{t('monitors.cancel')}</AlertDialogCancel>
                        <AlertDialogAction
                            onClick={() =>
                                router.post(`/incidents/${incidentId}/resolution`, {}, { preserveScroll: true })
                            }
                        >
                            {t('incidents.close.action')}
                        </AlertDialogAction>
                    </AlertDialogFooter>
                </AlertDialogContent>
            </AlertDialog>
        </>
    );
}
