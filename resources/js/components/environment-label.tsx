import { t } from '@/lib/i18n';
import { cn } from '@/lib/utils';
import type { TagColor } from '@/types/tags';

// The tag palette at a lower strength, so the square label still reads as quieter than a tag.
const colors: Record<TagColor, string> = {
    slate: 'bg-surface-raised text-muted-foreground',
    blue: 'bg-tag-blue/12 text-tag-blue',
    cyan: 'bg-tag-cyan/12 text-tag-cyan',
    indigo: 'bg-tag-indigo/12 text-tag-indigo',
    pink: 'bg-tag-pink/12 text-tag-pink',
    orange: 'bg-tag-orange/12 text-tag-orange',
};

/** The presets as rows write them, where every letter is taken from the name of the monitor. */
const short: Record<string, string> = {
    [t('monitors.environment.presets.production').toLowerCase()]: t('monitors.environment.short.production'),
    [t('monitors.environment.presets.staging').toLowerCase()]: t('monitors.environment.short.staging'),
    [t('monitors.environment.presets.development').toLowerCase()]: t('monitors.environment.short.development'),
    [t('monitors.environment.presets.testing').toLowerCase()]: t('monitors.environment.short.testing'),
};

/** Where a monitor runs: square and in capitals, so it never reads as a tag or a status. */
export function EnvironmentLabel({
    name,
    color = 'slate',
    isShort = false,
    className,
}: {
    name: string;
    color?: TagColor;
    isShort?: boolean;
    className?: string;
}) {
    return (
        <span
            title={isShort ? name : undefined}
            className={cn(
                'inline-flex h-5 max-w-28 min-w-0 items-center rounded-sm px-1.5 font-mono text-[10px] font-medium tracking-wide uppercase transition-colors',
                colors[color],
                className,
            )}
        >
            <span className="sr-only">{t('monitors.environment.label')}: </span>
            <span className="truncate">{(isShort && short[name.toLowerCase()]) || name}</span>
        </span>
    );
}

const presets = [
    t('monitors.environment.presets.production'),
    t('monitors.environment.presets.staging'),
    t('monitors.environment.presets.development'),
    t('monitors.environment.presets.testing'),
];

/** The presets first, in their usual order and as stored if already used, then every other name in use. */
export function environmentSuggestions(names: string[]): string[] {
    const stored = (preset: string) => names.find((name) => name.toLowerCase() === preset.toLowerCase()) ?? preset;
    const others = names.filter((name) => !presets.some((preset) => preset.toLowerCase() === name.toLowerCase()));

    return [...presets.map(stored), ...others];
}
