import { router } from '@inertiajs/react';
import { Boxes, FolderClosed, Pause, Play, Tag as TagIcon, Trash2, X } from 'lucide-react';
import { useCallback, useEffect, useMemo, useState, type FormEvent } from 'react';

import { NamePicker } from '@/components/name-picker';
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
import { WithTooltip } from '@/components/ui/tooltip';
import { t } from '@/lib/i18n';

/** Matches the server's limit on one action. */
const MAX_SELECTED = 500;
/** Matches the longest group name the server accepts. */
const GROUP_MAX_LENGTH = 64;
/** Matches the longest tag name the server accepts. */
const TAG_MAX_LENGTH = 32;

export interface MonitorSelection {
    /** The picked monitors that are still listed, in no particular order. */
    ids: string[];
    isSelected: (id: string) => boolean;
    /** Picks or drops every monitor in `ids` at once. */
    toggle: (ids: string[], selected: boolean) => void;
    clear: () => void;
}

/** Monitors picked on the overview. A monitor that leaves the list, such as after a delete, leaves the selection. */
export function useMonitorSelection(listed: string[]): MonitorSelection {
    const [picked, setPicked] = useState<Set<string>>(new Set());
    const ids = useMemo(() => listed.filter((id) => picked.has(id)), [listed, picked]);
    const clear = useCallback(() => setPicked(new Set()), []);

    useEffect(() => {
        if (ids.length === 0) {
            return;
        }

        const onKeyDown = (event: KeyboardEvent) => event.key === 'Escape' && clear();
        window.addEventListener('keydown', onKeyDown);

        return () => window.removeEventListener('keydown', onKeyDown);
    }, [ids.length, clear]);

    return {
        ids,
        isSelected: (id) => picked.has(id),
        toggle: (toggled, selected) =>
            setPicked((current) => {
                const next = new Set(current);
                toggled.forEach((id) => (selected ? next.add(id) : next.delete(id)));

                return next;
            }),
        clear,
    };
}

type Action = 'group' | 'tag' | 'delete' | null;

interface Props {
    selection: MonitorSelection;
    /** How many monitors the overview lists, for "select all". */
    listed: string[];
    groups: string[];
    tags: string[];
}

/** The actions for the picked monitors, floating at the bottom of the screen while anything is picked. */
export function SelectionBar({ selection, listed, groups, tags }: Props) {
    const [action, setAction] = useState<Action>(null);
    const [isBusy, setBusy] = useState(false);
    const count = selection.ids.length;
    const plural = count === 1 ? 'one' : 'other';
    const isTooMany = count > MAX_SELECTED;

    if (count === 0) {
        return null;
    }

    function send(method: 'post' | 'put' | 'delete', url: string, data: Record<string, unknown> = {}) {
        router.visit(url, {
            method,
            data: { monitor_ids: selection.ids, ...data },
            preserveScroll: true,
            onStart: () => setBusy(true),
            onFinish: () => setBusy(false),
            onSuccess: () => {
                setAction(null);
                selection.clear();
            },
        });
    }

    const close = (open: boolean) => !open && setAction(null);
    const isDisabled = isBusy || isTooMany;

    return (
        <>
            <div
                role="toolbar"
                aria-label={t('monitors.selection.label')}
                className="fixed inset-x-4 bottom-4 z-20 mx-auto flex max-w-3xl animate-in flex-wrap items-center gap-2 rounded-xl border bg-card px-3 py-2 shadow-lg duration-200 fade-in slide-in-from-bottom-2 motion-reduce:animate-none"
            >
                <WithTooltip label={t('monitors.selection.clear')}>
                    <Button
                        variant="ghost"
                        size="icon-sm"
                        aria-label={t('monitors.selection.clear')}
                        onClick={selection.clear}
                    >
                        <X />
                    </Button>
                </WithTooltip>
                <span className="text-sm font-medium tabular-nums" aria-live="polite">
                    {t('monitors.selection.count', { count })}
                </span>
                {count < listed.length && (
                    <button
                        type="button"
                        onClick={() => selection.toggle(listed, true)}
                        className="rounded-sm text-xs font-medium text-brand outline-none hover:underline focus-visible:ring-[3px] focus-visible:ring-ring/50"
                    >
                        {t('monitors.selection.all', { count: listed.length })}
                    </button>
                )}
                {isTooMany && (
                    <span className="text-xs text-status-down">
                        {t('monitors.selection.tooMany', { max: MAX_SELECTED })}
                    </span>
                )}

                <div className="ml-auto flex flex-wrap items-center gap-1">
                    <Button
                        variant="ghost"
                        size="sm"
                        disabled={isDisabled}
                        onClick={() => send('post', '/monitor-selection/pause')}
                    >
                        <Pause /> {t('monitors.selection.pause')}
                    </Button>
                    <Button
                        variant="ghost"
                        size="sm"
                        disabled={isDisabled}
                        onClick={() => send('delete', '/monitor-selection/pause')}
                    >
                        <Play /> {t('monitors.selection.resume')}
                    </Button>
                    <Button variant="ghost" size="sm" disabled={isDisabled} onClick={() => setAction('group')}>
                        <FolderClosed /> {t('monitors.selection.group')}
                    </Button>
                    <Button variant="ghost" size="sm" disabled={isDisabled} onClick={() => setAction('tag')}>
                        <TagIcon /> {t('monitors.selection.tag')}
                    </Button>
                    <Button
                        variant="ghost"
                        size="sm"
                        disabled={isDisabled}
                        onClick={() => router.visit(`/services/create?monitors=${selection.ids.join(',')}`)}
                    >
                        <Boxes /> {t('monitors.selection.service')}
                    </Button>
                    <Button
                        variant="ghost"
                        size="sm"
                        disabled={isDisabled}
                        className="text-destructive hover:bg-destructive/10 hover:text-destructive"
                        onClick={() => setAction('delete')}
                    >
                        <Trash2 /> {t('monitors.selection.delete')}
                    </Button>
                </div>
            </div>

            <NameDialog
                key={`group-${action === 'group'}`}
                open={action === 'group'}
                onOpenChange={close}
                title={t(`monitors.selection.groupDialog.title.${plural}`, { count })}
                description={t('monitors.selection.groupDialog.description')}
                label={t('monitors.group.label')}
                placeholder={t('monitors.group.placeholder')}
                hint={t('monitors.group.hint')}
                options={groups}
                maxLength={GROUP_MAX_LENGTH}
                isOptional
                submit={t('monitors.selection.groupDialog.submit')}
                isBusy={isBusy}
                onSubmit={(name) => send('put', '/monitor-selection/group', { group: name })}
            />
            <NameDialog
                key={`tag-${action === 'tag'}`}
                open={action === 'tag'}
                onOpenChange={close}
                title={t(`monitors.selection.tagDialog.title.${plural}`, { count })}
                description={t('monitors.selection.tagDialog.description')}
                label={t('monitors.selection.tagDialog.label')}
                placeholder={t('monitors.selection.tagDialog.placeholder')}
                hint={t('monitors.selection.tagDialog.hint')}
                options={tags}
                maxLength={TAG_MAX_LENGTH}
                submit={t('monitors.selection.tagDialog.submit')}
                isBusy={isBusy}
                onSubmit={(name) => name && send('post', '/monitor-selection/tags', { tag: { name } })}
            />

            <AlertDialog open={action === 'delete'} onOpenChange={close}>
                <AlertDialogContent>
                    <AlertDialogHeader>
                        <AlertDialogTitle>
                            {t(`monitors.selection.deleteDialog.title.${plural}`, { count })}
                        </AlertDialogTitle>
                        <AlertDialogDescription>
                            {t('monitors.selection.deleteDialog.description')}
                        </AlertDialogDescription>
                    </AlertDialogHeader>
                    <AlertDialogFooter>
                        <AlertDialogCancel>{t('monitors.cancel')}</AlertDialogCancel>
                        <AlertDialogAction disabled={isBusy} onClick={() => send('delete', '/monitor-selection')}>
                            {t(`monitors.selection.deleteDialog.submit.${plural}`, { count })}
                        </AlertDialogAction>
                    </AlertDialogFooter>
                </AlertDialogContent>
            </AlertDialog>
        </>
    );
}

/** Asks for one name, picked from the ones in use or typed new. */
function NameDialog({
    open,
    onOpenChange,
    title,
    description,
    label,
    placeholder,
    hint,
    options,
    maxLength,
    isOptional = false,
    submit,
    isBusy,
    onSubmit,
}: {
    open: boolean;
    onOpenChange: (open: boolean) => void;
    title: string;
    description: string;
    label: string;
    placeholder: string;
    hint: string;
    options: string[];
    maxLength: number;
    /** Leaving the name empty is a choice of its own, such as no group. */
    isOptional?: boolean;
    submit: string;
    isBusy: boolean;
    onSubmit: (name: string | null) => void;
}) {
    const [name, setName] = useState<string | null>(null);
    const trimmed = name?.trim() || null;

    function send(event: FormEvent) {
        event.preventDefault();
        onSubmit(trimmed);
    }

    return (
        <Dialog open={open} onOpenChange={onOpenChange}>
            <DialogContent>
                <DialogHeader>
                    <DialogTitle>{title}</DialogTitle>
                    <DialogDescription>{description}</DialogDescription>
                </DialogHeader>
                <form onSubmit={send} className="grid gap-5">
                    <NamePicker
                        id="selection-name"
                        label={label}
                        hint={hint}
                        placeholder={placeholder}
                        value={name}
                        options={options}
                        maxLength={maxLength}
                        onChange={setName}
                    />
                    <DialogFooter>
                        <DialogClose asChild>
                            <Button type="button" variant="ghost">
                                {t('monitors.cancel')}
                            </Button>
                        </DialogClose>
                        <Button type="submit" disabled={isBusy || (!isOptional && trimmed === null)}>
                            {submit}
                        </Button>
                    </DialogFooter>
                </form>
            </DialogContent>
        </Dialog>
    );
}
