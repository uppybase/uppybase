import type { LucideIcon } from 'lucide-react';
import type { ReactNode } from 'react';

import { cn } from '@/lib/utils';

const tones = {
    brand: 'bg-brand-soft text-brand',
    up: 'bg-status-up/15 text-status-up',
    maintenance: 'bg-status-maintenance/15 text-status-maintenance',
    muted: 'bg-accent text-muted-foreground',
} as const;

interface Props {
    icon?: LucideIcon;
    /** The color of the icon; brand unless the emptiness itself says something, such as no incidents. */
    tone?: keyof typeof tones;
    title: string;
    description?: string;
    /** A list inside a settings page is a part of the page, so it takes less room and no heading. */
    compact?: boolean;
    className?: string;
    /** What to do about the emptiness: usually one button. */
    children?: ReactNode;
}

/** What a list shows when it has nothing in it yet: what belongs here and how to add the first one. */
export function EmptyState({ icon: Icon, tone = 'brand', title, description, compact, className, children }: Props) {
    const Title = compact ? 'p' : 'h2';

    return (
        <div
            className={cn(
                'flex flex-col items-center gap-3 rounded-xl border border-dashed px-6 text-center',
                compact ? 'py-16' : 'py-20',
                className,
            )}
        >
            {Icon && (
                <span className={cn('flex size-10 items-center justify-center rounded-full', tones[tone])}>
                    <Icon className="size-5" />
                </span>
            )}
            <div className="grid justify-items-center gap-1">
                <Title className={cn('font-medium', compact && 'text-sm')}>{title}</Title>
                {description && <p className="max-w-md text-sm text-muted-foreground">{description}</p>}
            </div>
            {children && <div className="mt-2 flex flex-wrap justify-center gap-2">{children}</div>}
        </div>
    );
}
