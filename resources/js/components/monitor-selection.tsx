import { router } from '@inertiajs/react';
import {
    BellRing,
    Boxes,
    ChevronDown,
    FolderClosed,
    Layers,
    Megaphone,
    Pause,
    Play,
    SlidersHorizontal,
    Tag as TagIcon,
    Tags,
    Timer,
    Trash2,
    Wrench,
    X,
} from 'lucide-react';
import { useCallback, useEffect, useMemo, useState } from 'react';
import { toast } from 'sonner';

import { environmentSuggestions } from '@/components/environment-label';
import { ManagedSelectionNotice } from '@/components/managed-by';
import type { Filters } from '@/components/monitor-filters';
import { ChannelsDialog, IntervalDialog, NameDialog } from '@/components/selection-dialogs';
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
    DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { WithTooltip } from '@/components/ui/tooltip';
import { t } from '@/lib/i18n';
import type { Channel, MonitorListing } from '@/types';

/** Matches the server's limit on monitors picked one by one. Everything a filter shows has no limit. */
const MAX_PICKED = 5000;
/** The form for a service gets the picked monitors in its address, which has to stay within what a proxy accepts. */
const MAX_IN_SERVICE = 200;
/** The form for maintenance gets hand-picked monitors the same way. */
const MAX_IN_MAINTENANCE = 100;
/** Looking up which status pages show the picked monitors goes the same way. */
const MAX_IN_ANNOUNCEMENT = 200;
/** Matches how many the server deletes while someone waits; more go in the background. */
const DELETED_AT_ONCE = 10;
/** Pausing more than this is worth a second look: nobody hears of an outage of any of them. */
const PAUSED_UNASKED = 25;
/** Matches the longest group name the server accepts. */
const GROUP_MAX_LENGTH = 64;
/** Matches the longest tag and environment name the server accepts. */
const TAG_MAX_LENGTH = 32;

export interface MonitorSelection {
    /** The picked monitors that are still listed, in no particular order. */
    ids: string[];
    /** Whether it is everything the filters show, however many that turn out to be. */
    isAll: boolean;
    isSelected: (id: string) => boolean;
    /** Picks or drops every monitor in `ids` at once. */
    toggle: (ids: string[], selected: boolean) => void;
    selectAll: () => void;
    clear: () => void;
}

/**
 * Monitors picked on the overview. A monitor that leaves the list, such as after a delete, leaves the selection.
 * Everything that `scope`, the filters, shows can be picked as such; other filters end that.
 */
export function useMonitorSelection(listed: string[], scope: string): MonitorSelection {
    const [picked, setPicked] = useState<Set<string>>(new Set());
    const [allOf, setAllOf] = useState<string | null>(null);

    if (allOf !== null && allOf !== scope) {
        setAllOf(null);
    }

    const isAll = allOf === scope;
    const ids = useMemo(() => (isAll ? listed : listed.filter((id) => picked.has(id))), [isAll, listed, picked]);
    const clear = useCallback(() => {
        setPicked(new Set());
        setAllOf(null);
    }, []);

    useEffect(() => {
        if (ids.length === 0) {
            return;
        }

        const onKeyDown = (event: KeyboardEvent) => event.key === 'Escape' && !event.defaultPrevented && clear();
        window.addEventListener('keydown', onKeyDown);

        return () => window.removeEventListener('keydown', onKeyDown);
    }, [ids.length, clear]);

    return {
        ids,
        isAll,
        isSelected: (id) => isAll || picked.has(id),
        toggle: (toggled, selected) => {
            const next = new Set(isAll ? listed : picked);
            toggled.forEach((id) => (selected ? next.add(id) : next.delete(id)));
            setPicked(next);
            setAllOf(null);
        },
        selectAll: () => {
            setPicked(new Set());
            setAllOf(scope);
        },
        clear,
    };
}

type Action = 'group' | 'environment' | 'interval' | 'channels' | 'tag' | 'untag' | 'pause' | 'delete' | null;

interface Props {
    selection: MonitorSelection;
    /** The monitors the overview lists. */
    listed: MonitorListing[];
    filters: Filters;
    /** Everything the filters show as labels in an address, when they are all labels. */
    labelsQuery: string | null;
    groups: string[];
    environments: string[];
    tags: string[];
    /** Every channel, once a dialog asked for them. */
    channels: Channel[] | undefined;
}

/** The actions for the picked monitors, floating at the bottom of the screen while anything is picked. */
export function SelectionBar({ selection, listed, filters, labelsQuery, groups, environments, tags, channels }: Props) {
    const [action, setAction] = useState<Action>(null);
    const [isBusy, setBusy] = useState(false);
    const selected = useMemo(() => {
        const ids = new Set(selection.ids);

        return listed.filter((monitor) => ids.has(monitor.id));
    }, [selection.ids, listed]);
    const count = selected.length;
    const plural = count === 1 ? 'one' : 'other';
    const isTooMany = !selection.isAll && count > MAX_PICKED;

    if (count === 0) {
        return null;
    }

    function send(method: 'post' | 'put' | 'delete', path: string, data: Record<string, unknown> = {}) {
        // All of them go as the filters and what those show here; the server refuses when they show others by now.
        const { sort: _, ...filter } = filters;
        const chosen = selection.isAll ? { filter, shown: selection.ids } : { monitor_ids: selection.ids };

        router.visit(`/monitor-selection${path}`, {
            method,
            data: { selection: chosen, ...data } as never,
            preserveScroll: true,
            preserveState: true,
            onStart: () => setBusy(true),
            onFinish: () => setBusy(false),
            onSuccess: () => {
                setAction(null);
                selection.clear();
            },
            onError: (errors) => {
                setAction(null);
                toast.error(Object.values(errors)[0], { duration: Infinity });
            },
        });
    }

    function planMaintenance() {
        if (selection.isAll && labelsQuery) {
            router.visit(`/maintenance/create?${labelsQuery}`);
        } else if (count > MAX_IN_MAINTENANCE) {
            toast.info(t('monitors.selection.maintenanceTooMany', { max: MAX_IN_MAINTENANCE }));
        } else {
            router.visit(`/maintenance/create?monitors=${selection.ids.join(',')}`);
        }
    }

    function announce() {
        if (selection.isAll && labelsQuery) {
            router.visit(`/announcements/create?${labelsQuery}`);
        } else if (count > MAX_IN_ANNOUNCEMENT) {
            toast.info(t('monitors.selection.announceTooMany', { max: MAX_IN_ANNOUNCEMENT }));
        } else {
            router.visit(`/announcements/create?monitors=${selection.ids.join(',')}`);
        }
    }

    function createService() {
        if (count > MAX_IN_SERVICE) {
            toast.info(t('monitors.selection.serviceTooMany', { max: MAX_IN_SERVICE }));
        } else {
            router.visit(`/services/create?monitors=${selection.ids.join(',')}`);
        }
    }

    const pause = () => send('post', '/pause');
    const isDisabled = isBusy || isTooMany;
    const dialog = (of: NonNullable<Action>) => ({
        key: `${of}-${action === of}`,
        open: action === of,
        onOpenChange: (open: boolean) => !open && setAction(null),
        isBusy,
        notice,
    });
    const notice = (
        <ManagedSelectionNotice managed={selected.filter((monitor) => monitor.managed_by).length} count={count} />
    );
    const worn = [...new Set(selected.flatMap((monitor) => monitor.tags.map((tag) => tag.name)))].sort((a, b) =>
        a.localeCompare(b),
    );
    const edits = [
        { action: 'group', icon: FolderClosed },
        { action: 'environment', icon: Layers },
        { action: 'interval', icon: Timer },
        { action: 'channels', icon: BellRing },
        { action: 'tag', icon: TagIcon },
        ...(worn.length > 0 ? ([{ action: 'untag', icon: Tags }] as const) : []),
    ] as const;

    return (
        <>
            <div
                role="toolbar"
                aria-label={t('monitors.selection.label')}
                className="fixed inset-x-4 bottom-4 z-20 mx-auto flex max-w-5xl animate-in flex-wrap items-center gap-2 rounded-xl border bg-card px-3 py-2 shadow-lg duration-200 fade-in slide-in-from-bottom-2 motion-reduce:animate-none"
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
                        onClick={selection.selectAll}
                        className="rounded-sm text-xs font-medium text-brand outline-none hover:underline focus-visible:ring-[3px] focus-visible:ring-ring/50"
                    >
                        {t('monitors.selection.all', { count: listed.length })}
                    </button>
                )}
                {isTooMany && (
                    <span className="text-xs text-status-down">
                        {t('monitors.selection.tooMany', { max: MAX_PICKED })}
                    </span>
                )}

                <div className="ml-auto flex flex-wrap items-center gap-1">
                    <Button
                        variant="ghost"
                        size="sm"
                        disabled={isDisabled}
                        onClick={() => (count > PAUSED_UNASKED ? setAction('pause') : pause())}
                    >
                        <Pause /> {t('monitors.selection.pause')}
                    </Button>
                    <Button variant="ghost" size="sm" disabled={isDisabled} onClick={() => send('delete', '/pause')}>
                        <Play /> {t('monitors.selection.resume')}
                    </Button>
                    <DropdownMenu>
                        <DropdownMenuTrigger asChild>
                            <Button
                                variant="ghost"
                                size="sm"
                                disabled={isDisabled}
                                aria-label={t('monitors.selection.editLabel')}
                            >
                                <SlidersHorizontal /> {t('monitors.selection.edit')} <ChevronDown />
                            </Button>
                        </DropdownMenuTrigger>
                        <DropdownMenuContent align="end" className="min-w-44">
                            {edits.map(({ action: edit, icon: Icon }) => (
                                <DropdownMenuItem key={edit} onSelect={() => setAction(edit)}>
                                    <Icon />{' '}
                                    {t(
                                        edit === 'untag'
                                            ? 'monitors.selection.tagRemove'
                                            : `monitors.selection.${edit}`,
                                    )}
                                </DropdownMenuItem>
                            ))}
                        </DropdownMenuContent>
                    </DropdownMenu>
                    <Button variant="ghost" size="sm" disabled={isDisabled} onClick={planMaintenance}>
                        <Wrench /> {t('monitors.selection.maintenance')}
                    </Button>
                    <Button variant="ghost" size="sm" disabled={isDisabled} onClick={announce}>
                        <Megaphone /> {t('monitors.selection.announce')}
                    </Button>
                    <Button variant="ghost" size="sm" disabled={isDisabled} onClick={createService}>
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
                {...dialog('group')}
                title={t(`monitors.selection.groupDialog.title.${plural}`, { count })}
                description={t('monitors.selection.groupDialog.description')}
                label={t('monitors.group.label')}
                placeholder={t('monitors.group.placeholder')}
                hint={t('monitors.group.hint')}
                options={groups}
                maxLength={GROUP_MAX_LENGTH}
                isOptional
                submit={t('monitors.selection.groupDialog.submit')}
                onSubmit={(name) => send('put', '/group', { group: name })}
            />
            <NameDialog
                {...dialog('environment')}
                title={t(`monitors.selection.environmentDialog.title.${plural}`, { count })}
                description={t('monitors.selection.environmentDialog.description')}
                label={t('monitors.environment.label')}
                placeholder={t('monitors.environment.placeholder')}
                hint={t('monitors.environment.hint')}
                options={environmentSuggestions(environments)}
                maxLength={TAG_MAX_LENGTH}
                isOptional
                submit={t('monitors.selection.environmentDialog.submit')}
                onSubmit={(name) => send('put', '/environment', { environment: name })}
            />
            <NameDialog
                {...dialog('tag')}
                title={t(`monitors.selection.tagDialog.title.${plural}`, { count })}
                description={t('monitors.selection.tagDialog.description')}
                label={t('monitors.selection.tagDialog.label')}
                placeholder={t('monitors.selection.tagDialog.placeholder')}
                hint={t('monitors.selection.tagDialog.hint')}
                options={tags}
                maxLength={TAG_MAX_LENGTH}
                submit={t('monitors.selection.tagDialog.submit')}
                onSubmit={(name) => name && send('post', '/tags', { tag: { name } })}
            />
            <NameDialog
                {...dialog('untag')}
                title={t(`monitors.selection.removeTagDialog.title.${plural}`, { count })}
                description={t('monitors.selection.removeTagDialog.description')}
                label={t('monitors.selection.removeTagDialog.label')}
                placeholder={t('monitors.selection.removeTagDialog.placeholder')}
                hint={t('monitors.selection.removeTagDialog.hint')}
                options={worn}
                maxLength={TAG_MAX_LENGTH}
                isKnown
                submit={t('monitors.selection.removeTagDialog.submit')}
                onSubmit={(name) => name && send('delete', '/tags', { tag: name })}
            />
            <IntervalDialog
                {...dialog('interval')}
                title={t(`monitors.selection.intervalDialog.title.${plural}`, { count })}
                onSubmit={(seconds) => send('put', '/interval', { interval_seconds: seconds })}
            />
            <ChannelsDialog
                {...dialog('channels')}
                title={t(`monitors.selection.channelsDialog.title.${plural}`, { count })}
                channels={channels}
                onSubmit={(mode, ids, all) =>
                    send(({ add: 'post', remove: 'delete', replace: 'put' } as const)[mode], '/channels', {
                        notification_channel_ids: ids,
                        all_channels: all,
                    })
                }
            />

            <AlertDialog open={action === 'pause'} onOpenChange={(open) => !open && setAction(null)}>
                <AlertDialogContent>
                    <AlertDialogHeader>
                        <AlertDialogTitle>{t('monitors.selection.pauseDialog.title', { count })}</AlertDialogTitle>
                        <AlertDialogDescription>
                            {t('monitors.selection.pauseDialog.description')}
                        </AlertDialogDescription>
                    </AlertDialogHeader>
                    {notice}
                    <AlertDialogFooter>
                        <AlertDialogCancel>{t('monitors.cancel')}</AlertDialogCancel>
                        <AlertDialogAction disabled={isBusy} onClick={pause}>
                            {t('monitors.selection.pauseDialog.submit', { count })}
                        </AlertDialogAction>
                    </AlertDialogFooter>
                </AlertDialogContent>
            </AlertDialog>
            <AlertDialog open={action === 'delete'} onOpenChange={(open) => !open && setAction(null)}>
                <AlertDialogContent>
                    <AlertDialogHeader>
                        <AlertDialogTitle>
                            {t(`monitors.selection.deleteDialog.title.${plural}`, { count })}
                        </AlertDialogTitle>
                        <AlertDialogDescription>
                            {t('monitors.selection.deleteDialog.description')}{' '}
                            {count > DELETED_AT_ONCE && t('monitors.selection.deleteDialog.background')}
                        </AlertDialogDescription>
                    </AlertDialogHeader>
                    {notice}
                    <AlertDialogFooter>
                        <AlertDialogCancel>{t('monitors.cancel')}</AlertDialogCancel>
                        <AlertDialogAction disabled={isBusy} onClick={() => send('delete', '')}>
                            {t(`monitors.selection.deleteDialog.submit.${plural}`, { count })}
                        </AlertDialogAction>
                    </AlertDialogFooter>
                </AlertDialogContent>
            </AlertDialog>
        </>
    );
}
