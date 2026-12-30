import { Command } from 'cmdk';
import { Check, ChevronDown, Search, type LucideIcon } from 'lucide-react';
import { useState } from 'react';

import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover';
import { useServerSearch } from '@/hooks/use-server-search';
import { t } from '@/lib/i18n';
import { matchesWords } from '@/lib/search';
import { cn } from '@/lib/utils';

/** More than anyone reads through; typing narrows it down. */
const MOST_LISTED = 100;

export interface Choice {
    value: string;
    label: string;
}

interface Props {
    icon: LucideIcon;
    label: string;
    allLabel: string;
    current: Choice | undefined;
    /** Looks like the other filters around it. */
    triggerClassName: string;
    onChoose: (value: string | null) => void;
}

/** A filter to pick from a list that is too long to look through, by typing part of a name. */
export function SearchMenu({ options, ...menu }: Props & { options: Choice[] }) {
    const [term, setTerm] = useState('');
    const [open, setOpen] = useState(false);
    const matches = options.filter((option) => matchesWords(term, [option.label]));

    return (
        <Menu
            {...menu}
            open={open}
            onOpenChange={setOpen}
            term={term}
            onTerm={setTerm}
            choices={matches.slice(0, MOST_LISTED)}
            total={matches.length}
            emptyLabel={t('monitors.filters.noMatch')}
        />
    );
}

/** The same for one monitor out of all of them, which the server searches. */
export function MonitorSearchMenu(menu: Props) {
    const [term, setTerm] = useState('');
    const [open, setOpen] = useState(false);
    const { found, isPending, hasFailed } = useServerSearch(term, open);

    return (
        <Menu
            {...menu}
            open={open}
            onOpenChange={setOpen}
            term={term}
            onTerm={setTerm}
            choices={found.monitors.map(({ id, name }) => ({ value: id, label: name }))}
            total={found.monitors_total}
            emptyLabel={t(hasFailed ? 'palette.failed' : isPending ? 'palette.searching' : 'monitors.filters.noMatch')}
        />
    );
}

function Menu({
    icon: Icon,
    label,
    allLabel,
    current,
    triggerClassName,
    onChoose,
    open,
    onOpenChange,
    term,
    onTerm,
    choices,
    total,
    emptyLabel,
}: Props & {
    open: boolean;
    onOpenChange: (open: boolean) => void;
    term: string;
    onTerm: (term: string) => void;
    choices: Choice[];
    /** How many match, listed or not. */
    total: number;
    emptyLabel: string;
}) {
    function toggle(next: boolean) {
        onTerm('');
        onOpenChange(next);
    }

    function choose(value: string | null) {
        toggle(false);
        onChoose(value);
    }

    return (
        <Popover open={open} onOpenChange={toggle}>
            <PopoverTrigger className={triggerClassName}>
                <Icon className="size-3.5 shrink-0" />
                {current ? (
                    <span className="truncate">
                        <span className="sr-only">{label}: </span>
                        {current.label}
                    </span>
                ) : (
                    label
                )}
                <ChevronDown className="size-3.5 shrink-0 opacity-70" />
            </PopoverTrigger>
            <PopoverContent
                align="start"
                collisionPadding={16}
                className="max-w-[calc(100vw-2rem)] overflow-hidden p-0"
            >
                <Command shouldFilter={false} label={label}>
                    <div className="flex items-center gap-2 border-b px-3">
                        <Search className="size-3.5 shrink-0 text-subtle" />
                        <Command.Input
                            value={term}
                            onValueChange={onTerm}
                            placeholder={t('monitors.filters.search')}
                            className="h-9 w-full bg-transparent text-sm outline-none placeholder:text-muted-foreground"
                        />
                    </div>
                    <Command.List label={label} className="max-h-72 overflow-y-auto p-1">
                        {term.trim() === '' && (
                            <Option label={allLabel} value="all" isCurrent={!current} onSelect={() => choose(null)} />
                        )}
                        {choices.map((choice) => (
                            <Option
                                key={choice.value}
                                value={`choice ${choice.value}`}
                                label={choice.label}
                                isCurrent={choice.value === current?.value}
                                onSelect={() => choose(choice.value)}
                            />
                        ))}
                    </Command.List>
                    {choices.length === 0 && (
                        <p role="status" className="px-3 pb-3 text-sm text-muted-foreground">
                            {emptyLabel}
                        </p>
                    )}
                    {total > choices.length && (
                        <p className="border-t px-3 py-2 text-xs text-subtle">
                            {t('monitors.filters.more', { count: total - choices.length })}
                        </p>
                    )}
                </Command>
            </PopoverContent>
        </Popover>
    );
}

function Option({
    label,
    value,
    isCurrent,
    onSelect,
}: {
    label: string;
    value: string;
    isCurrent: boolean;
    onSelect: () => void;
}) {
    return (
        <Command.Item
            value={value}
            onSelect={onSelect}
            className="flex cursor-default items-center gap-2 rounded-md px-2 py-1.5 text-sm outline-none select-none data-[selected=true]:bg-brand-soft"
        >
            <Check className={cn('size-4 shrink-0', !isCurrent && 'invisible')} />
            <span className="truncate">{label}</span>
        </Command.Item>
    );
}
