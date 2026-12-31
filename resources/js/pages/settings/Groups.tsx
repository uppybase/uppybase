import { EmptyState } from '@/components/empty-state';
import { Link, router, useForm, usePage } from '@inertiajs/react';
import { FolderClosed, Pause, Pencil, Play, Plus, Trash2 } from 'lucide-react';
import { useEffect, useState, type FormEvent, type ReactNode } from 'react';

import { Field } from '@/components/field';
import { filterHref } from '@/components/monitor-filters';
import { NoMatch } from '@/components/no-match';
import { RowActions } from '@/components/row-actions';
import { SearchInput } from '@/components/search-input';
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
    DialogTrigger,
} from '@/components/ui/dialog';
import { DropdownMenuItem, DropdownMenuSeparator } from '@/components/ui/dropdown-menu';
import { WindowedList } from '@/components/windowed-list';
import { useUrlFilters } from '@/hooks/use-url-filters';
import { AppLayout } from '@/layouts/app-layout';
import { SettingsLayout } from '@/layouts/settings-layout';
import { t } from '@/lib/i18n';
import { matchesWords } from '@/lib/search';
import type { MonitorGroup } from '@/types';

interface GroupSummary extends MonitorGroup {
    monitors_count: number;
    paused_count: number;
    /** Paused and waiting to be deleted with all it has, so it cannot be deleted on its own. */
    is_offboarding: boolean;
}

const MAX_LENGTH = 64;

/** A list this short is in view at once, and a search field only clutter. */
const SEARCH_FROM = 5;
/** What a group measures in the list, until it has been drawn. */
const ROW_HEIGHT = 57;

export default function Groups({ groups }: { groups: GroupSummary[] }) {
    const { filters, set, clear } = useUrlFilters(['search']);
    const refused = usePage().props.errors?.group;
    const shown = groups.filter(({ name }) => matchesWords(filters.search, [name]));

    return (
        <SettingsLayout
            title={t('groups.title')}
            description={t('groups.description')}
            action={
                <GroupDialog>
                    <Button size="sm">
                        <Plus /> {t('groups.new')}
                    </Button>
                </GroupDialog>
            }
        >
            {refused && (
                <p role="alert" className="rounded-xl border border-status-down/40 bg-status-down/10 px-4 py-3 text-sm">
                    {refused}
                </p>
            )}
            {groups.length > SEARCH_FROM && (
                <div role="search">
                    <SearchInput
                        label={t('groups.search')}
                        value={filters.search}
                        onChange={(term) => set('search', term)}
                    />
                </div>
            )}
            {groups.length === 0 ? (
                <EmptyState
                    compact
                    icon={FolderClosed}
                    title={t('groups.empty.title')}
                    description={t('groups.empty.description')}
                />
            ) : shown.length === 0 ? (
                <NoMatch text={t('groups.noMatch')} action={t('groups.showAll')} onClear={clear} />
            ) : (
                <WindowedList
                    items={shown}
                    rowHeight={ROW_HEIGHT}
                    className="rounded-xl border bg-card"
                    rowsClassName="divide-y"
                >
                    {(group) => <GroupRow key={group.id} group={group} />}
                </WindowedList>
            )}
        </SettingsLayout>
    );
}

Groups.layout = (page: ReactNode) => <AppLayout>{page}</AppLayout>;

function GroupRow({ group }: { group: GroupSummary }) {
    const [dialog, setDialog] = useState<'rename' | 'delete' | null>(null);
    const close = (open: boolean) => !open && setDialog(null);
    const pauseUrl = `/groups/${group.id}/pause`;

    return (
        <div role="listitem" className="flex items-center gap-4 px-5 py-3">
            <div className="flex min-w-0 flex-1 items-center gap-2.5">
                <FolderClosed className="size-4 shrink-0 text-muted-foreground" />
                <Link
                    href={`/groups/${group.id}`}
                    className="truncate rounded-sm text-sm font-medium outline-none hover:underline focus-visible:ring-[3px] focus-visible:ring-ring/50"
                >
                    {group.name}
                </Link>
            </div>
            <MonitorCount group={group} />
            <RowActions label={t('groups.actions', { name: group.name })}>
                <DropdownMenuItem
                    disabled={group.paused_count === group.monitors_count}
                    onSelect={() => router.post(pauseUrl, {}, { preserveScroll: true })}
                >
                    <Pause /> {t('groups.pause')}
                </DropdownMenuItem>
                <DropdownMenuItem
                    disabled={group.paused_count === 0}
                    onSelect={() => router.delete(pauseUrl, { preserveScroll: true })}
                >
                    <Play /> {t('groups.resume')}
                </DropdownMenuItem>
                <DropdownMenuSeparator />
                <DropdownMenuItem onSelect={() => setDialog('rename')}>
                    <Pencil /> {t('groups.edit')}
                </DropdownMenuItem>
                <DropdownMenuItem variant="destructive" onSelect={() => setDialog('delete')}>
                    <Trash2 /> {t('groups.delete')}
                </DropdownMenuItem>
            </RowActions>
            <GroupDialog group={group} open={dialog === 'rename'} onOpenChange={close} />
            <DeleteGroup group={group} open={dialog === 'delete'} onOpenChange={close} />
        </div>
    );
}

function MonitorCount({ group }: { group: GroupSummary }) {
    if (group.monitors_count === 0) {
        return <span className="text-sm text-subtle">{t('groups.count.none')}</span>;
    }

    return (
        <Link
            href={filterHref({ group: group.name })}
            aria-label={t('groups.count.show', { name: group.name })}
            className="rounded-sm text-sm text-muted-foreground tabular-nums underline-offset-4 outline-none hover:text-foreground hover:underline focus-visible:ring-[3px] focus-visible:ring-ring/50"
        >
            {group.monitors_count === 1
                ? t('groups.count.one')
                : t('groups.count.other', { count: group.monitors_count })}
        </Link>
    );
}

interface DialogControl {
    open?: boolean;
    onOpenChange?: (open: boolean) => void;
}

/** Creates a group, or renames the one given. It opens from its trigger, or from a row's menu through `open`. */
function GroupDialog({
    group,
    children,
    open: controlled,
    onOpenChange,
}: { group?: GroupSummary; children?: ReactNode } & DialogControl) {
    const [inner, setInner] = useState(false);
    const open = controlled ?? inner;
    const form = useForm<{ name: string }>({ name: group?.name ?? '' });
    const { setData, clearErrors } = form;
    const name = group?.name ?? '';

    // A rename starts from the group as it is now, which may have changed since the page first loaded...
    useEffect(() => {
        if (open) {
            clearErrors();
            setData({ name });
        }
    }, [open, name, setData, clearErrors]);

    function submit(event: FormEvent) {
        event.preventDefault();

        const options = { preserveScroll: true, onSuccess: () => toggle(false) };

        if (group) {
            form.put(`/settings/groups/${group.id}`, options);
        } else {
            form.post('/settings/groups', options);
        }
    }

    function toggle(next: boolean) {
        setInner(next);
        onOpenChange?.(next);
    }

    return (
        <Dialog open={open} onOpenChange={toggle}>
            {children && <DialogTrigger asChild>{children}</DialogTrigger>}
            <DialogContent>
                <DialogHeader>
                    <DialogTitle>{group ? t('groups.form.editTitle') : t('groups.form.createTitle')}</DialogTitle>
                    <DialogDescription>
                        {group ? t('groups.form.editDescription') : t('groups.form.createDescription')}
                    </DialogDescription>
                </DialogHeader>

                <form onSubmit={submit} className="grid gap-5">
                    <Field
                        name="name"
                        label={t('groups.form.name')}
                        placeholder={t('groups.form.namePlaceholder')}
                        value={form.data.name}
                        error={form.errors.name}
                        maxLength={MAX_LENGTH}
                        onChange={(event) => form.setData('name', event.target.value)}
                        autoFocus
                        required
                    />
                    <DialogFooter>
                        <DialogClose asChild>
                            <Button type="button" variant="ghost">
                                {t('groups.cancel')}
                            </Button>
                        </DialogClose>
                        <Button type="submit" disabled={form.processing}>
                            {group ? t('groups.form.save') : t('groups.form.create')}
                        </Button>
                    </DialogFooter>
                </form>
            </DialogContent>
        </Dialog>
    );
}

function DeleteGroup({ group, open, onOpenChange }: { group: GroupSummary } & DialogControl) {
    const count = group.monitors_count;
    const description = group.is_offboarding
        ? t('groups.confirm.offboarding')
        : count === 0
          ? t('groups.confirm.none')
          : count === 1
            ? t('groups.confirm.one')
            : t('groups.confirm.other', { count });

    return (
        <AlertDialog open={open} onOpenChange={onOpenChange}>
            <AlertDialogContent>
                <AlertDialogHeader>
                    <AlertDialogTitle>{t('groups.confirm.title', { name: group.name })}</AlertDialogTitle>
                    <AlertDialogDescription>{description}</AlertDialogDescription>
                </AlertDialogHeader>
                <AlertDialogFooter>
                    <AlertDialogCancel>{t('groups.cancel')}</AlertDialogCancel>
                    {group.is_offboarding ? (
                        <AlertDialogAction onClick={() => router.visit(`/groups/${group.id}/offboarding`)}>
                            {t('offboarding.continue')}
                        </AlertDialogAction>
                    ) : (
                        <AlertDialogAction
                            onClick={() => router.delete(`/settings/groups/${group.id}`, { preserveScroll: true })}
                        >
                            {t('groups.confirm.submit')}
                        </AlertDialogAction>
                    )}
                </AlertDialogFooter>
            </AlertDialogContent>
        </AlertDialog>
    );
}
