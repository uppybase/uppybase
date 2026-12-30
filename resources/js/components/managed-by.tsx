import { FileCode } from 'lucide-react';

import { WithTooltip } from '@/components/ui/tooltip';
import { t } from '@/lib/i18n';
import { cn } from '@/lib/utils';
import type { ManagedBy } from '@/types';

/** Tools whose name is not written with one capital. */
const toolNames: Record<string, string> = { opentofu: 'OpenTofu', cdktf: 'CDKTF' };

export function managerName({ tool, scope }: ManagedBy): string {
    const name = toolNames[tool.toLowerCase()] ?? tool.charAt(0).toUpperCase() + tool.slice(1);

    return scope ? `${name} (${scope})` : name;
}

/** How the overview filters on a tool. */
export function managerValue({ tool, scope }: ManagedBy): string {
    return scope ? `${tool}/${scope}` : tool;
}

/** Tells that a tool keeps something. `iconOnly` is for rows, where most of them would say the same. */
export function ManagedByBadge({
    managedBy,
    iconOnly = false,
    className,
}: {
    managedBy: ManagedBy | null | undefined;
    iconOnly?: boolean;
    className?: string;
}) {
    if (!managedBy) {
        return null;
    }

    const label = t('managedBy.label', { name: managerName(managedBy) });

    return (
        <WithTooltip label={iconOnly ? `${label}. ${t('managedBy.hint')}` : t('managedBy.hint')}>
            <span
                className={cn(
                    'relative z-10 inline-flex shrink-0 items-center gap-1 text-muted-foreground',
                    iconOnly ? 'text-subtle' : 'max-w-full rounded-full border px-2 py-0.5 text-xs',
                    className,
                )}
            >
                <FileCode aria-hidden className="size-3.5 shrink-0" />
                <span className={iconOnly ? 'sr-only' : 'truncate'}>{label}</span>
            </span>
        </WithTooltip>
    );
}

/** Warns whoever is about to change or delete something that a tool may undo it. It never stops them. */
export function ManagedByNotice({ managedBy }: { managedBy: ManagedBy | null | undefined }) {
    if (!managedBy) {
        return null;
    }

    return (
        <CodeWarning>
            <span className="font-medium text-foreground">
                {t('managedBy.notice', { name: managerName(managedBy) })}
            </span>{' '}
            {t('managedBy.noticeHint')}
        </CodeWarning>
    );
}

/** The same for a selection, of which often only a part is kept by a tool. */
export function ManagedSelectionNotice({ managed, count }: { managed: number; count: number }) {
    if (managed === 0) {
        return null;
    }

    const key = count === 1 ? 'one' : managed === count ? 'all' : 'some';

    return <CodeWarning>{t(`monitors.selection.managed.${key}`, { managed, count })}</CodeWarning>;
}

function CodeWarning({ children }: { children: React.ReactNode }) {
    return (
        <p className="flex items-start gap-2 rounded-lg border border-status-degraded/40 bg-status-degraded/10 px-3 py-2.5 text-left text-sm text-muted-foreground">
            <FileCode aria-hidden className="mt-0.5 size-4 shrink-0 text-status-degraded" />
            <span>{children}</span>
        </p>
    );
}
