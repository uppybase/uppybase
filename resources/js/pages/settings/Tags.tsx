import { EmptyState } from '@/components/empty-state';
import { Link, router, useForm } from '@inertiajs/react';
import { Pencil, Plus, Tags as TagsIcon, Trash2 } from 'lucide-react';
import { useEffect, useState, type FormEvent, type ReactNode } from 'react';

import { ColorPicker } from '@/components/color-picker';
import { Field } from '@/components/field';
import { NoMatch } from '@/components/no-match';
import { RowActions } from '@/components/row-actions';
import { TagChip } from '@/components/tag-chip';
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
import { DropdownMenuItem } from '@/components/ui/dropdown-menu';
import { WindowedList } from '@/components/windowed-list';
import { useUrlFilters } from '@/hooks/use-url-filters';
import { AppLayout } from '@/layouts/app-layout';
import { SettingsLayout } from '@/layouts/settings-layout';
import { t } from '@/lib/i18n';
import { matchesWords } from '@/lib/search';
import type { Tag, TagColor } from '@/types/tags';

interface TagSummary extends Tag {
    monitors_count: number;
}

const MAX_LENGTH = 32;

/** A list this short is in view at once, and a search field only clutter. */
const SEARCH_FROM = 5;
/** What a tag measures in the list, until it has been drawn. */
const ROW_HEIGHT = 57;

export default function Tags({ tags }: { tags: TagSummary[] }) {
    const { filters, set, clear } = useUrlFilters(['search']);
    const shown = tags.filter(({ name }) => matchesWords(filters.search, [name]));

    return (
        <SettingsLayout
            title={t('tags.title')}
            description={t('tags.description')}
            action={
                <TagDialog>
                    <Button size="sm">
                        <Plus /> {t('tags.new')}
                    </Button>
                </TagDialog>
            }
        >
            {tags.length > SEARCH_FROM && (
                <div role="search">
                    <SearchInput
                        label={t('tags.search')}
                        value={filters.search}
                        onChange={(term) => set('search', term)}
                    />
                </div>
            )}
            {tags.length === 0 ? (
                <EmptyState
                    compact
                    icon={TagsIcon}
                    title={t('tags.empty.title')}
                    description={t('tags.empty.description')}
                >
                    <TagDialog>
                        <Button size="sm" variant="outline">
                            <Plus /> {t('tags.new')}
                        </Button>
                    </TagDialog>
                </EmptyState>
            ) : shown.length === 0 ? (
                <NoMatch text={t('tags.noMatch')} action={t('tags.showAll')} onClear={clear} />
            ) : (
                <WindowedList
                    items={shown}
                    rowHeight={ROW_HEIGHT}
                    className="rounded-xl border bg-card"
                    rowsClassName="divide-y"
                >
                    {(tag) => <TagRow key={tag.id} tag={tag} />}
                </WindowedList>
            )}
        </SettingsLayout>
    );
}

Tags.layout = (page: ReactNode) => <AppLayout>{page}</AppLayout>;

function TagRow({ tag }: { tag: TagSummary }) {
    const [dialog, setDialog] = useState<'edit' | 'delete' | null>(null);
    const close = (open: boolean) => !open && setDialog(null);

    return (
        <div role="listitem" className="flex items-center gap-4 px-5 py-3">
            <div className="min-w-0 flex-1">
                <TagChip color={tag.color}>
                    <span className="truncate">{tag.name}</span>
                </TagChip>
            </div>
            <MonitorCount tag={tag} />
            <RowActions label={t('tags.actions', { name: tag.name })}>
                <DropdownMenuItem onSelect={() => setDialog('edit')}>
                    <Pencil /> {t('tags.edit')}
                </DropdownMenuItem>
                <DropdownMenuItem variant="destructive" onSelect={() => setDialog('delete')}>
                    <Trash2 /> {t('tags.delete')}
                </DropdownMenuItem>
            </RowActions>
            <TagDialog tag={tag} open={dialog === 'edit'} onOpenChange={close} />
            <DeleteTag tag={tag} open={dialog === 'delete'} onOpenChange={close} />
        </div>
    );
}

function MonitorCount({ tag }: { tag: TagSummary }) {
    if (tag.monitors_count === 0) {
        return <span className="text-sm text-subtle">{t('tags.count.none')}</span>;
    }

    return (
        <Link
            href={`/monitors?${new URLSearchParams({ tag: tag.name }).toString()}`}
            aria-label={t('tags.count.show', { name: tag.name })}
            className="rounded-sm text-sm text-muted-foreground tabular-nums underline-offset-4 outline-none hover:text-foreground hover:underline focus-visible:ring-[3px] focus-visible:ring-ring/50"
        >
            {countLabel(tag.monitors_count)}
        </Link>
    );
}

function countLabel(count: number): string {
    return count === 1 ? t('tags.count.one') : t('tags.count.other', { count });
}

interface DialogControl {
    open?: boolean;
    onOpenChange?: (open: boolean) => void;
}

/** Creates a tag, or edits the one given. It opens from its trigger, or from a row's menu through `open`. */
function TagDialog({
    tag,
    children,
    open: controlled,
    onOpenChange,
}: { tag?: TagSummary; children?: ReactNode } & DialogControl) {
    const [inner, setInner] = useState(false);
    const open = controlled ?? inner;
    const name = tag?.name ?? '';
    const color = tag?.color ?? 'blue';
    const form = useForm<{ name: string; color: TagColor }>({ name, color });
    const { setData, clearErrors } = form;

    // An edit starts from the tag as it is now, which may have changed since the page first loaded...
    useEffect(() => {
        if (open) {
            clearErrors();
            setData({ name, color });
        }
    }, [open, name, color, setData, clearErrors]);

    function submit(event: FormEvent) {
        event.preventDefault();

        const options = { preserveScroll: true, onSuccess: () => toggle(false) };

        if (tag) {
            form.put(`/settings/tags/${tag.id}`, options);
        } else {
            form.post('/settings/tags', options);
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
                    <DialogTitle>{tag ? t('tags.form.editTitle') : t('tags.form.createTitle')}</DialogTitle>
                    <DialogDescription>
                        {tag ? t('tags.form.editDescription') : t('tags.form.createDescription')}
                    </DialogDescription>
                </DialogHeader>

                <form onSubmit={submit} className="grid gap-5">
                    <Field
                        name="name"
                        label={t('tags.form.name')}
                        placeholder={t('tags.form.namePlaceholder')}
                        value={form.data.name}
                        error={form.errors.name}
                        maxLength={MAX_LENGTH}
                        onChange={(event) => form.setData('name', event.target.value)}
                        autoFocus
                        required
                    />
                    <ColorPicker
                        label={t('tags.form.color')}
                        value={form.data.color}
                        error={form.errors.color}
                        onChange={(color) => form.setData('color', color)}
                    />
                    <div className="flex items-center gap-3 rounded-lg border border-dashed px-3 py-2.5">
                        <span className="text-xs font-medium tracking-wide text-subtle uppercase">
                            {t('tags.form.preview')}
                        </span>
                        <TagChip color={form.data.color}>
                            <span className="truncate">{form.data.name.trim() || t('tags.form.namePlaceholder')}</span>
                        </TagChip>
                    </div>
                    <DialogFooter>
                        <DialogClose asChild>
                            <Button type="button" variant="ghost">
                                {t('tags.cancel')}
                            </Button>
                        </DialogClose>
                        <Button type="submit" disabled={form.processing}>
                            {tag ? t('tags.form.save') : t('tags.form.create')}
                        </Button>
                    </DialogFooter>
                </form>
            </DialogContent>
        </Dialog>
    );
}

function DeleteTag({ tag, open, onOpenChange }: { tag: TagSummary } & DialogControl) {
    const count = tag.monitors_count;
    const description =
        count === 0 ? t('tags.confirm.none') : count === 1 ? t('tags.confirm.one') : t('tags.confirm.other', { count });

    return (
        <AlertDialog open={open} onOpenChange={onOpenChange}>
            <AlertDialogContent>
                <AlertDialogHeader>
                    <AlertDialogTitle>{t('tags.confirm.title', { name: tag.name })}</AlertDialogTitle>
                    <AlertDialogDescription>{description}</AlertDialogDescription>
                </AlertDialogHeader>
                <AlertDialogFooter>
                    <AlertDialogCancel>{t('tags.cancel')}</AlertDialogCancel>
                    <AlertDialogAction
                        onClick={() => router.delete(`/settings/tags/${tag.id}`, { preserveScroll: true })}
                    >
                        {t('tags.confirm.submit')}
                    </AlertDialogAction>
                </AlertDialogFooter>
            </AlertDialogContent>
        </AlertDialog>
    );
}
