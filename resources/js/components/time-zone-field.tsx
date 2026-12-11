import { Command } from 'cmdk';
import { Check, ChevronsUpDown } from 'lucide-react';
import { useState } from 'react';

import { Label } from '@/components/ui/label';
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover';
import { t } from '@/lib/i18n';
import { timeZones } from '@/lib/maintenance';
import { cn } from '@/lib/utils';

interface Props {
    name: string;
    label: string;
    hint?: string;
    error?: string;
    value: string;
    onChange: (zone: string) => void;
    /** What an empty field stands for. With it the field may be left empty. */
    emptyLabel?: string;
}

const itemClass =
    'flex cursor-default items-center gap-2 rounded-sm px-2 py-1.5 text-sm outline-hidden select-none data-[selected=true]:bg-brand-soft';

/** An IANA time zone, found by typing a part of its name. */
export function TimeZoneField({ name, label, hint, error, value, onChange, emptyLabel }: Props) {
    const [open, setOpen] = useState(false);
    const describedBy = error ? `${name}-error` : hint ? `${name}-hint` : undefined;

    const choose = (zone: string) => {
        onChange(zone);
        setOpen(false);
    };

    return (
        <div className="grid content-start gap-2">
            <Label htmlFor={name}>{label}</Label>
            <Popover open={open} onOpenChange={setOpen}>
                <PopoverTrigger asChild>
                    <button
                        id={name}
                        type="button"
                        role="combobox"
                        aria-expanded={open}
                        aria-invalid={Boolean(error)}
                        aria-describedby={describedBy}
                        className={cn(
                            'flex h-9 w-full min-w-0 items-center justify-between gap-2 rounded-md border border-input bg-transparent px-3 text-left text-base shadow-xs transition-[color,box-shadow] outline-none md:text-sm dark:bg-input/30',
                            'focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50',
                            'aria-invalid:border-destructive aria-invalid:ring-destructive/20',
                            !value && 'text-muted-foreground',
                        )}
                    >
                        <span className="truncate">{value || emptyLabel || t('timeZone.choose')}</span>
                        <ChevronsUpDown className="size-3.5 shrink-0 opacity-60" />
                    </button>
                </PopoverTrigger>
                <PopoverContent align="start" className="w-(--radix-popover-trigger-width) min-w-64 p-0">
                    <Command label={label}>
                        <Command.Input
                            placeholder={t('timeZone.search')}
                            className="h-9 w-full border-b bg-transparent px-3 text-sm outline-none placeholder:text-muted-foreground"
                        />
                        <Command.List className="max-h-64 overflow-y-auto p-1">
                            <Command.Empty className="py-6 text-center text-sm text-muted-foreground">
                                {t('timeZone.none')}
                            </Command.Empty>
                            {emptyLabel && (
                                <Command.Item value={emptyLabel} onSelect={() => choose('')} className={itemClass}>
                                    <span className="flex-1 truncate">{emptyLabel}</span>
                                    {!value && <Check className="size-3.5 text-muted-foreground" />}
                                </Command.Item>
                            )}
                            {timeZones().map((zone) => (
                                <Command.Item
                                    key={zone}
                                    value={zone}
                                    keywords={[zone.replaceAll('_', ' ')]}
                                    onSelect={() => choose(zone)}
                                    className={itemClass}
                                >
                                    <span className="flex-1 truncate">{zone}</span>
                                    {zone === value && <Check className="size-3.5 text-muted-foreground" />}
                                </Command.Item>
                            ))}
                        </Command.List>
                    </Command>
                </PopoverContent>
            </Popover>
            {error ? (
                <p id={`${name}-error`} className="text-sm text-destructive">
                    {error}
                </p>
            ) : (
                hint && (
                    <p id={`${name}-hint`} className="text-sm text-muted-foreground">
                        {hint}
                    </p>
                )
            )}
        </div>
    );
}
