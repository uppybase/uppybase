import { router } from '@inertiajs/react';
import { useEffect, useState, type FormEvent, type ReactNode } from 'react';

import { channelIcons } from '@/components/channel-icon';
import { DurationField } from '@/components/duration-field';
import { NamePicker } from '@/components/name-picker';
import { SearchInput } from '@/components/search-input';
import { Segmented } from '@/components/segmented';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import {
    Dialog,
    DialogClose,
    DialogContent,
    DialogDescription,
    DialogFooter,
    DialogHeader,
    DialogTitle,
} from '@/components/ui/dialog';
import { t } from '@/lib/i18n';
import type { Channel } from '@/types';

/** Asks for one name, picked from the ones in use or typed new. */
export function NameDialog({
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
    isKnown = false,
    notice,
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
    /** Only a name from the options will do. */
    isKnown?: boolean;
    notice?: ReactNode;
    submit: string;
    isBusy: boolean;
    onSubmit: (name: string | null) => void;
}) {
    const [name, setName] = useState<string | null>(null);
    const trimmed = name?.trim() || null;
    const isMissing = isKnown ? !options.some((option) => option === trimmed) : !isOptional && trimmed === null;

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
                    {notice}
                    <DialogFooter>
                        <DialogClose asChild>
                            <Button type="button" variant="ghost">
                                {t('monitors.cancel')}
                            </Button>
                        </DialogClose>
                        <Button type="submit" disabled={isBusy || isMissing}>
                            {submit}
                        </Button>
                    </DialogFooter>
                </form>
            </DialogContent>
        </Dialog>
    );
}

interface DialogProps {
    open: boolean;
    onOpenChange: (open: boolean) => void;
    title: string;
    notice?: ReactNode;
    isBusy: boolean;
}

/** The shell the dialogs with a form of their own share. */
function FormDialog({
    open,
    onOpenChange,
    title,
    description,
    notice,
    submit,
    isDisabled,
    onSubmit,
    children,
}: Omit<DialogProps, 'isBusy'> & {
    description: string;
    submit: string;
    isDisabled: boolean;
    onSubmit: () => void;
    children: ReactNode;
}) {
    return (
        <Dialog open={open} onOpenChange={onOpenChange}>
            <DialogContent>
                <DialogHeader>
                    <DialogTitle>{title}</DialogTitle>
                    <DialogDescription>{description}</DialogDescription>
                </DialogHeader>
                <form
                    onSubmit={(event) => {
                        event.preventDefault();
                        onSubmit();
                    }}
                    className="grid min-w-0 gap-5"
                >
                    {children}
                    {notice}
                    <DialogFooter>
                        <DialogClose asChild>
                            <Button type="button" variant="ghost">
                                {t('monitors.cancel')}
                            </Button>
                        </DialogClose>
                        <Button type="submit" disabled={isDisabled}>
                            {submit}
                        </Button>
                    </DialogFooter>
                </form>
            </DialogContent>
        </Dialog>
    );
}

/** Matches what the server accepts for a push monitor, the kind that can wait longest. */
const LONGEST_INTERVAL = 31 * 24 * 60 * 60;

export function IntervalDialog({ isBusy, onSubmit, ...dialog }: DialogProps & { onSubmit: (seconds: number) => void }) {
    const [seconds, setSeconds] = useState<number | ''>(60);
    const isValid = seconds !== '' && seconds >= 20 && seconds <= LONGEST_INTERVAL;

    return (
        <FormDialog
            {...dialog}
            description={t('monitors.selection.intervalDialog.description')}
            submit={t('monitors.selection.intervalDialog.submit')}
            isDisabled={isBusy || !isValid}
            onSubmit={() => isValid && onSubmit(seconds)}
        >
            <DurationField
                name="selection-interval"
                label={t('monitors.selection.intervalDialog.label')}
                hint={t('monitors.selection.intervalDialog.hint')}
                value={seconds}
                units={['second', 'minute', 'hour', 'day']}
                onChange={setSeconds}
            />
        </FormDialog>
    );
}

const channelModes = ['add', 'remove', 'replace'] as const;

type ChannelMode = (typeof channelModes)[number];

/** From this many channels on, looking for one takes a search field. */
const SEARCH_CHANNELS_FROM = 8;

export function ChannelsDialog({
    channels,
    isBusy,
    onSubmit,
    ...dialog
}: DialogProps & {
    /** Asked for when the dialog opens; absent until they are here. */
    channels: Channel[] | undefined;
    onSubmit: (mode: ChannelMode, ids: string[], all: boolean) => void;
}) {
    const [mode, setMode] = useState<ChannelMode>('add');
    const [ids, setIds] = useState<string[]>([]);
    const [isAll, setAll] = useState(false);
    const [term, setTerm] = useState('');
    const isEvery = mode === 'replace' && isAll;
    const needle = term.trim().toLowerCase();
    const shown = channels?.filter((channel) => channel.name.toLowerCase().includes(needle)) ?? [];

    useEffect(() => {
        if (dialog.open) {
            router.reload({ only: ['channels'] });
        }
    }, [dialog.open]);

    return (
        <FormDialog
            {...dialog}
            description={t('monitors.selection.channelsDialog.description')}
            submit={t(`monitors.selection.channelsDialog.submit.${mode}`)}
            isDisabled={isBusy || (!isEvery && ids.length === 0)}
            onSubmit={() => onSubmit(mode, isEvery ? [] : ids, isEvery)}
        >
            <div className="grid gap-2">
                <div>
                    <Segmented<ChannelMode>
                        label={t('monitors.selection.channelsDialog.mode')}
                        value={mode}
                        options={channelModes.map((value) => ({
                            value,
                            label: t(`monitors.selection.channelsDialog.modes.${value}`),
                        }))}
                        onChange={setMode}
                    />
                </div>
                <p className="text-sm text-muted-foreground">{t(`monitors.selection.channelsDialog.hints.${mode}`)}</p>
            </div>

            {mode === 'replace' && (
                <label className="flex cursor-pointer items-center gap-3 text-sm font-medium">
                    <Checkbox checked={isAll} onCheckedChange={(checked) => setAll(checked === true)} />
                    {t('monitors.selection.channelsDialog.all')}
                </label>
            )}

            {!isEvery && (
                <div className="grid min-w-0 gap-2">
                    {(channels?.length ?? 0) >= SEARCH_CHANNELS_FROM && (
                        <SearchInput
                            label={t('monitors.selection.channelsDialog.search')}
                            value={term}
                            onChange={setTerm}
                        />
                    )}
                    {!channels && (
                        <p className="text-sm text-muted-foreground">
                            {t('monitors.selection.channelsDialog.loading')}
                        </p>
                    )}
                    <ul className="max-h-60 overflow-y-auto">
                        {shown.map((channel) => {
                            const Icon = channelIcons[channel.kind];

                            return (
                                <li key={channel.id}>
                                    <label className="flex cursor-pointer items-center gap-3 rounded-md px-2 py-2 hover:bg-accent">
                                        <Checkbox
                                            checked={ids.includes(channel.id)}
                                            onCheckedChange={(checked) =>
                                                setIds(
                                                    checked === true
                                                        ? [...ids, channel.id]
                                                        : ids.filter((id) => id !== channel.id),
                                                )
                                            }
                                        />
                                        <Icon className="size-4 shrink-0 text-muted-foreground" />
                                        <span className="min-w-0 truncate text-sm font-medium">{channel.name}</span>
                                        {!channel.enabled && (
                                            <span className="shrink-0 rounded-full border px-1.5 text-[11px] text-muted-foreground">
                                                {t('monitors.alerts.disabled')}
                                            </span>
                                        )}
                                    </label>
                                </li>
                            );
                        })}
                    </ul>
                </div>
            )}
        </FormDialog>
    );
}
