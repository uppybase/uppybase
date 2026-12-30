import { Link } from '@inertiajs/react';
import { Check, Search, Server } from 'lucide-react';
import { useEffect, useId, useState, type ReactNode } from 'react';

import { channelIcons } from '@/components/channel-icon';
import { Segmented } from '@/components/segmented';
import { tagChipColors } from '@/components/tag-chip';
import { Input } from '@/components/ui/input';
import { longDuration, parseDuration, scopeKinds, shortDuration } from '@/lib/automations';
import { t } from '@/lib/i18n';
import { cn } from '@/lib/utils';
import type { EditorOptions, Scope, Targets } from '@/types/automations';
import type { TagColor } from '@/types/tags';

export interface Choice {
    id: string;
    name: string;
    icon?: ReactNode;
    hint?: string;
    color?: TagColor;
}

/** A checklist that grows a search field once it is long enough to need one. */
export function ChoiceList({
    label,
    choices,
    selected,
    onChange,
    empty,
}: {
    label: string;
    choices: Choice[];
    selected: string[];
    onChange: (selected: string[]) => void;
    empty?: ReactNode;
}) {
    const [query, setQuery] = useState('');
    const visible = choices.filter((choice) => choice.name.toLowerCase().includes(query.trim().toLowerCase()));

    if (choices.length === 0) {
        return <div className="rounded-md border border-dashed px-3 py-3 text-sm text-muted-foreground">{empty}</div>;
    }

    return (
        <div className="grid gap-1.5">
            {choices.length > 6 && (
                <div className="relative">
                    <Search className="pointer-events-none absolute top-1/2 left-2.5 size-3.5 -translate-y-1/2 text-muted-foreground" />
                    <Input
                        value={query}
                        onChange={(event) => setQuery(event.target.value)}
                        placeholder={t('automations.pickers.search')}
                        aria-label={t('automations.pickers.searchIn', { label })}
                        className="h-8 pl-8"
                    />
                </div>
            )}
            <ul
                role="group"
                aria-label={label}
                className="relative grid max-h-60 gap-0.5 overflow-y-auto rounded-md border p-1"
            >
                {visible.map((choice) => {
                    const isSelected = selected.includes(choice.id);

                    return (
                        <li key={choice.id}>
                            <button
                                type="button"
                                role="checkbox"
                                aria-checked={isSelected}
                                onClick={() =>
                                    onChange(
                                        isSelected
                                            ? selected.filter((id) => id !== choice.id)
                                            : [...selected, choice.id],
                                    )
                                }
                                className="flex w-full items-center gap-2.5 rounded-sm px-2 py-1.5 text-left text-sm outline-none hover:bg-accent focus-visible:bg-accent focus-visible:ring-[3px] focus-visible:ring-ring/50"
                            >
                                <span
                                    className={cn(
                                        'flex size-4 shrink-0 items-center justify-center rounded-[4px] border border-input transition-colors',
                                        isSelected && 'border-brand bg-brand text-white',
                                    )}
                                >
                                    {isSelected && <Check className="size-3" />}
                                </span>
                                {choice.icon}
                                {choice.color ? (
                                    <span
                                        className={cn(
                                            'truncate rounded-full px-2 text-xs leading-5 font-medium',
                                            tagChipColors[choice.color],
                                        )}
                                    >
                                        {choice.name}
                                    </span>
                                ) : (
                                    <span className="truncate">{choice.name}</span>
                                )}
                                {choice.hint && (
                                    <span className="ml-auto shrink-0 rounded-full border px-1.5 text-[11px] text-muted-foreground">
                                        {choice.hint}
                                    </span>
                                )}
                            </button>
                        </li>
                    );
                })}
                {visible.length === 0 && (
                    <li className="px-2 py-3 text-center text-sm text-muted-foreground">
                        {t('automations.pickers.noMatch')}
                    </li>
                )}
            </ul>
        </div>
    );
}

export function scopeChoices(kind: Scope['kind'], options: EditorOptions): Choice[] {
    switch (kind) {
        case 'monitor':
            return options.monitors.map((monitor) => ({
                id: monitor.id,
                name: monitor.name,
                hint: t(`monitors.kind.${monitor.kind}`),
            }));
        case 'group':
            return options.groups;
        case 'tag':
            return options.tags;
        case 'environment':
            return options.environments;
        case 'service':
            return options.services;
        default:
            return [];
    }
}

export function ScopePicker({
    scope,
    options,
    isAboutServices = false,
    onChange,
}: {
    scope: Scope;
    /** Whether the trigger is about services instead of monitors. */
    isAboutServices?: boolean;
    options: EditorOptions;
    onChange: (scope: Scope) => void;
}) {
    return (
        <div className="grid gap-3">
            <Segmented<Scope['kind']>
                label={t(isAboutServices ? 'automations.scope.serviceLabel' : 'automations.scope.label')}
                value={scope.kind}
                options={scopeKinds(isAboutServices).map((kind) => ({
                    value: kind,
                    label: t(`automations.scope.kinds.${kind}`),
                }))}
                onChange={(kind) => onChange(kind === 'all' ? { kind } : { kind, ids: [] })}
            />
            {scope.kind === 'all' ? (
                <p className="text-sm text-muted-foreground">
                    {t(isAboutServices ? 'automations.scope.allServicesHint' : 'automations.scope.allHint')}
                </p>
            ) : (
                <ChoiceList
                    label={t(`automations.scope.kinds.${scope.kind}`)}
                    choices={scopeChoices(scope.kind, options)}
                    selected={scope.ids}
                    onChange={(ids) => onChange({ kind: scope.kind, ids })}
                    empty={t(`automations.scope.empty.${scope.kind}`)}
                />
            )}
        </div>
    );
}

export function channelChoices(options: EditorOptions): Choice[] {
    return options.channels.map((channel) => {
        const Icon = channelIcons[channel.kind];

        return {
            id: channel.id,
            name: channel.name,
            icon: <Icon className="size-4 shrink-0 text-muted-foreground" />,
            hint: channel.enabled ? undefined : t('automations.targets.disabled'),
        };
    });
}

export function TargetsPicker({
    targets,
    options,
    onChange,
}: {
    targets: Targets;
    options: EditorOptions;
    onChange: (targets: Targets) => void;
}) {
    const [remembered, setRemembered] = useState<string[]>(targets.kind === 'channels' ? targets.channel_ids : []);

    return (
        <div className="grid gap-3">
            <div role="radiogroup" aria-label={t('automations.targets.label')} className="grid gap-1.5">
                <TargetOption
                    checked={targets.kind === 'monitor_channels'}
                    onSelect={() => onChange({ kind: 'monitor_channels' })}
                    icon={<Server className="size-4" />}
                    title={t('automations.targets.monitorChannels')}
                    description={t('automations.targets.monitorChannelsHint')}
                />
                <TargetOption
                    checked={targets.kind === 'channels'}
                    onSelect={() => onChange({ kind: 'channels', channel_ids: remembered })}
                    icon={<Check className="size-4" />}
                    title={t('automations.targets.chosen')}
                    description={t('automations.targets.chosenHint')}
                />
            </div>
            {targets.kind === 'channels' && (
                <ChoiceList
                    label={t('automations.targets.channels')}
                    choices={channelChoices(options)}
                    selected={targets.channel_ids}
                    onChange={(channel_ids) => {
                        setRemembered(channel_ids);
                        onChange({ kind: 'channels', channel_ids });
                    }}
                    empty={
                        <>
                            {t('automations.targets.noChannels')}{' '}
                            <Link href="/notifications/create" className="text-brand hover:underline">
                                {t('automations.targets.createChannel')}
                            </Link>
                        </>
                    }
                />
            )}
        </div>
    );
}

function TargetOption({
    checked,
    onSelect,
    icon,
    title,
    description,
}: {
    checked: boolean;
    onSelect: () => void;
    icon: ReactNode;
    title: string;
    description: string;
}) {
    return (
        <button
            type="button"
            role="radio"
            aria-checked={checked}
            onClick={onSelect}
            className={cn(
                'flex items-start gap-3 rounded-lg border px-3 py-2.5 text-left transition-colors outline-none hover:border-border-strong focus-visible:ring-[3px] focus-visible:ring-ring/50',
                checked && 'border-brand bg-brand-soft hover:border-brand',
            )}
        >
            <span
                className={cn(
                    'mt-0.5 flex size-4 shrink-0 items-center justify-center rounded-full border border-input',
                    checked && 'border-brand',
                )}
            >
                {checked && <span className="size-2 rounded-full bg-brand" />}
            </span>
            <span className="grid gap-0.5">
                <span className="flex items-center gap-1.5 text-sm font-medium">
                    <span className="text-muted-foreground">{icon}</span>
                    {title}
                </span>
                <span className="text-xs text-muted-foreground">{description}</span>
            </span>
        </button>
    );
}

const presets = [300, 900, 3600, 86400];

/** A length of time typed the way people say it ("15m", "1h 30m"), read back in words. */
export function DurationInput({
    id,
    label,
    value,
    onChange,
    allowZero = false,
    presetValues = presets,
    className,
}: {
    id?: string;
    /** For fields without a visible label of their own. */
    label?: string;
    value: number;
    onChange: (seconds: number) => void;
    allowZero?: boolean;
    presetValues?: number[];
    className?: string;
}) {
    const fallbackId = useId();
    const inputId = id ?? fallbackId;
    const [text, setText] = useState(() => shortDuration(value));
    const parsed = parseDuration(text);
    const isValid = parsed !== null && (allowZero || parsed > 0);

    // Undo or another field can change the value underneath; follow it unless it is what was typed.
    useEffect(() => {
        setText((current) => (parseDuration(current) === value ? current : shortDuration(value)));
    }, [value]);

    function update(next: string) {
        setText(next);

        const seconds = parseDuration(next);

        if (seconds !== null && (allowZero || seconds > 0)) {
            onChange(seconds);
        }
    }

    return (
        <div className={cn('grid gap-1.5', className)}>
            <div className="flex items-center gap-2">
                <Input
                    id={inputId}
                    aria-label={label}
                    value={text}
                    onChange={(event) => update(event.target.value)}
                    onBlur={() => isValid && setText(shortDuration(parsed!))}
                    aria-invalid={!isValid}
                    aria-describedby={`${inputId}-words`}
                    spellCheck={false}
                    autoComplete="off"
                    className="w-28 font-mono"
                />
                <div className="flex flex-wrap gap-1">
                    {presetValues.map((preset) => (
                        <button
                            key={preset}
                            type="button"
                            onClick={() => update(shortDuration(preset))}
                            className={cn(
                                'rounded-md border px-1.5 py-0.5 font-mono text-[11px] text-muted-foreground transition-colors outline-none hover:border-border-strong hover:text-foreground focus-visible:ring-[3px] focus-visible:ring-ring/50',
                                parsed === preset && 'border-brand text-brand',
                            )}
                        >
                            {shortDuration(preset)}
                        </button>
                    ))}
                </div>
            </div>
            <p
                id={`${inputId}-words`}
                aria-live="polite"
                className={cn('text-xs', isValid ? 'text-muted-foreground' : 'text-destructive')}
            >
                {isValid ? longDuration(parsed!) : t('automations.duration.invalid')}
            </p>
        </div>
    );
}
