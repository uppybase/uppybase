import { Link, router, useForm } from '@inertiajs/react';
import { Layers, Pencil, Trash2 } from 'lucide-react';
import { useEffect, useState, type FormEvent, type ReactNode } from 'react';

import { ColorPicker } from '@/components/color-picker';
import { EnvironmentLabel } from '@/components/environment-label';
import { Field } from '@/components/field';
import { filterHref } from '@/components/monitor-filters';
import { RowActions } from '@/components/row-actions';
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
    Dialog,
    DialogClose,
    DialogContent,
    DialogDescription,
    DialogFooter,
    DialogHeader,
    DialogTitle,
} from '@/components/ui/dialog';
import { DropdownMenuItem } from '@/components/ui/dropdown-menu';
import { AppLayout } from '@/layouts/app-layout';
import { SettingsLayout } from '@/layouts/settings-layout';
import { t } from '@/lib/i18n';
import type { MonitorEnvironment } from '@/types';
import type { TagColor } from '@/types/tags';

interface EnvironmentSummary extends MonitorEnvironment {
    monitors_count: number;
}

const MAX_LENGTH = 32;

/** Environments are added by picking one for a monitor, so this page only edits and removes them. */
export default function Environments({ environments }: { environments: EnvironmentSummary[] }) {
    return (
        <SettingsLayout title={t('environments.title')} description={t('environments.description')}>
            {environments.length === 0 ? (
                <div className="flex flex-col items-center gap-3 rounded-xl border border-dashed px-6 py-16 text-center">
                    <span className="flex size-10 items-center justify-center rounded-full bg-brand-soft text-brand">
                        <Layers className="size-5" />
                    </span>
                    <div className="grid gap-1">
                        <p className="text-sm font-medium">{t('environments.empty.title')}</p>
                        <p className="max-w-sm text-sm text-muted-foreground">{t('environments.empty.description')}</p>
                    </div>
                </div>
            ) : (
                <ul className="divide-y rounded-xl border bg-card">
                    {environments.map((environment) => (
                        <EnvironmentRow key={environment.id} environment={environment} />
                    ))}
                </ul>
            )}
        </SettingsLayout>
    );
}

Environments.layout = (page: ReactNode) => <AppLayout>{page}</AppLayout>;

interface DialogControl {
    open: boolean;
    onOpenChange: (open: boolean) => void;
}

function EnvironmentRow({ environment }: { environment: EnvironmentSummary }) {
    const [dialog, setDialog] = useState<'edit' | 'delete' | null>(null);
    const close = (open: boolean) => !open && setDialog(null);

    return (
        <li className="flex items-center gap-4 px-5 py-3">
            <div className="flex min-w-0 flex-1 items-center gap-2.5">
                <EnvironmentLabel name={environment.name} color={environment.color} className="max-w-full" />
            </div>
            <MonitorCount environment={environment} />
            <RowActions label={t('environments.actions', { name: environment.name })}>
                <DropdownMenuItem onSelect={() => setDialog('edit')}>
                    <Pencil /> {t('environments.edit')}
                </DropdownMenuItem>
                <DropdownMenuItem variant="destructive" onSelect={() => setDialog('delete')}>
                    <Trash2 /> {t('environments.delete')}
                </DropdownMenuItem>
            </RowActions>
            <EditDialog environment={environment} open={dialog === 'edit'} onOpenChange={close} />
            <DeleteEnvironment environment={environment} open={dialog === 'delete'} onOpenChange={close} />
        </li>
    );
}

function MonitorCount({ environment }: { environment: EnvironmentSummary }) {
    if (environment.monitors_count === 0) {
        return <span className="text-sm text-subtle">{t('environments.count.none')}</span>;
    }

    return (
        <Link
            href={filterHref({ environment: environment.name })}
            aria-label={t('environments.count.show', { name: environment.name })}
            className="rounded-sm text-sm text-muted-foreground tabular-nums underline-offset-4 outline-none hover:text-foreground hover:underline focus-visible:ring-[3px] focus-visible:ring-ring/50"
        >
            {environment.monitors_count === 1
                ? t('environments.count.one')
                : t('environments.count.other', { count: environment.monitors_count })}
        </Link>
    );
}

function EditDialog({ environment, open, onOpenChange }: { environment: EnvironmentSummary } & DialogControl) {
    const form = useForm<{ name: string; color: TagColor }>({ name: environment.name, color: environment.color });
    const { setData, clearErrors } = form;
    const { name, color } = environment;

    // An edit starts from the environment as it is now, which may have changed since the page first loaded...
    useEffect(() => {
        if (open) {
            clearErrors();
            setData({ name, color });
        }
    }, [open, name, color, setData, clearErrors]);

    function submit(event: FormEvent) {
        event.preventDefault();

        form.put(`/settings/environments/${environment.id}`, {
            preserveScroll: true,
            onSuccess: () => onOpenChange(false),
        });
    }

    return (
        <Dialog open={open} onOpenChange={onOpenChange}>
            <DialogContent>
                <DialogHeader>
                    <DialogTitle>{t('environments.form.title')}</DialogTitle>
                    <DialogDescription>{t('environments.form.description')}</DialogDescription>
                </DialogHeader>

                <form onSubmit={submit} className="grid gap-5">
                    <Field
                        name="name"
                        label={t('environments.form.name')}
                        value={form.data.name}
                        error={form.errors.name}
                        maxLength={MAX_LENGTH}
                        onChange={(event) => form.setData('name', event.target.value)}
                        autoFocus
                        required
                    />
                    <ColorPicker
                        label={t('environments.form.color')}
                        value={form.data.color}
                        error={form.errors.color}
                        onChange={(next) => form.setData('color', next)}
                    />
                    <div className="flex items-center gap-3 rounded-lg border border-dashed px-3 py-2.5">
                        <span className="text-xs font-medium tracking-wide text-subtle uppercase">
                            {t('environments.form.preview')}
                        </span>
                        <EnvironmentLabel name={form.data.name.trim() || name} color={form.data.color} />
                    </div>
                    <DialogFooter>
                        <DialogClose asChild>
                            <Button type="button" variant="ghost">
                                {t('environments.cancel')}
                            </Button>
                        </DialogClose>
                        <Button type="submit" disabled={form.processing}>
                            {t('environments.form.save')}
                        </Button>
                    </DialogFooter>
                </form>
            </DialogContent>
        </Dialog>
    );
}

function DeleteEnvironment({ environment, open, onOpenChange }: { environment: EnvironmentSummary } & DialogControl) {
    const count = environment.monitors_count;
    const description =
        count === 0
            ? t('environments.confirm.none')
            : count === 1
              ? t('environments.confirm.one')
              : t('environments.confirm.other', { count });

    return (
        <AlertDialog open={open} onOpenChange={onOpenChange}>
            <AlertDialogContent>
                <AlertDialogHeader>
                    <AlertDialogTitle>{t('environments.confirm.title', { name: environment.name })}</AlertDialogTitle>
                    <AlertDialogDescription>{description}</AlertDialogDescription>
                </AlertDialogHeader>
                <AlertDialogFooter>
                    <AlertDialogCancel>{t('environments.cancel')}</AlertDialogCancel>
                    <AlertDialogAction
                        onClick={() =>
                            router.delete(`/settings/environments/${environment.id}`, { preserveScroll: true })
                        }
                    >
                        {t('environments.confirm.submit')}
                    </AlertDialogAction>
                </AlertDialogFooter>
            </AlertDialogContent>
        </AlertDialog>
    );
}
