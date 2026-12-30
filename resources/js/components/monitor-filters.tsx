import { Link, router } from '@inertiajs/react';
import { Check, ChevronDown, FolderClosed, Layers, type LucideIcon } from 'lucide-react';

import { SearchMenu } from '@/components/search-menu';
import { tagChipColors, tagTextColors } from '@/components/tag-chip';
import {
    DropdownMenu,
    DropdownMenuContent,
    DropdownMenuItem,
    DropdownMenuSeparator,
    DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { t } from '@/lib/i18n';
import { cn } from '@/lib/utils';
import type { Tag } from '@/types/tags';

export interface Filters {
    group: string | null;
    environment: string | null;
    tag: string | null;
    status: string | null;
}

/** The overview narrowed to these filters; they live in the URL so reloads and polling keep them. */
export function filterHref(filters: Partial<Filters>): string {
    const params = new URLSearchParams();

    for (const key of ['group', 'environment', 'tag', 'status'] as const) {
        const value = filters[key];

        if (value) {
            params.set(key, value);
        }
    }

    const query = params.toString();

    return query === '' ? '/monitors' : `/monitors?${query}`;
}

/** Changing a filter updates the list where it stands instead of animating in a whole new page. */
export const inPlace = { preserveScroll: true, preserveState: true } as const;

/** A menu longer than this gets a search field. */
const SEARCH_FROM = 10;

export const pill =
    'inline-flex h-7 max-w-full items-center gap-1.5 rounded-full border px-3 text-xs font-medium text-muted-foreground transition-colors outline-none hover:border-border-strong hover:text-foreground focus-visible:ring-[3px] focus-visible:ring-ring/50';

export const activePill = 'border-transparent bg-brand-soft text-brand hover:text-brand';

interface Props {
    groups: string[];
    environments: string[];
    tags: Tag[];
    active: Filters;
}

/** Group and environment pick from a menu, tags from a row of pills; every choice keeps the others. */
export function MonitorFilters({ groups, environments, tags, active }: Props) {
    if (groups.length === 0 && environments.length === 0 && tags.length === 0) {
        return null;
    }

    const hasMenus = groups.length > 0 || environments.length > 0;

    return (
        <nav aria-label={t('monitors.filters.label')}>
            <ul className="flex flex-wrap items-center gap-1.5">
                {groups.length > 0 && (
                    <li className="max-w-full">
                        <FilterMenu
                            icon={FolderClosed}
                            label={t('monitors.filters.group')}
                            allLabel={t('monitors.filters.allGroups')}
                            options={groups.map((group) => ({ value: group, label: group }))}
                            value={active.group}
                            hrefFor={(group) => filterHref({ ...active, group })}
                        />
                    </li>
                )}
                {environments.length > 0 && (
                    <li className="max-w-full">
                        <FilterMenu
                            icon={Layers}
                            label={t('monitors.filters.environment')}
                            allLabel={t('monitors.filters.allEnvironments')}
                            options={environments.map((environment) => ({ value: environment, label: environment }))}
                            value={active.environment}
                            hrefFor={(environment) => filterHref({ ...active, environment })}
                        />
                    </li>
                )}
                {hasMenus && tags.length > 0 && <li aria-hidden className="mx-1 h-4 w-px bg-border max-sm:hidden" />}
                {tags.length > 0 && (
                    <TagPills tags={tags} active={active.tag} hrefFor={(tag) => filterHref({ ...active, tag })} />
                )}
                {(active.group || active.environment || active.status) && (
                    <li>
                        <Link
                            href="/monitors"
                            preserveScroll
                            preserveState
                            className="ml-1 rounded-sm text-xs text-muted-foreground underline-offset-4 outline-none hover:text-foreground hover:underline focus-visible:ring-[3px] focus-visible:ring-ring/50"
                        >
                            {t('monitors.filters.clear')}
                        </Link>
                    </li>
                )}
            </ul>
        </nav>
    );
}

/** A pill that opens a menu of choices, one of which can be active; picking "all" clears it. */
export function FilterMenu({
    icon: Icon,
    label,
    allLabel,
    options,
    value,
    hrefFor,
}: {
    icon: LucideIcon;
    label: string;
    allLabel: string;
    options: { value: string; label: string }[];
    value: string | null;
    hrefFor: (value: string | null) => string;
}) {
    const visit = (next: string | null) => router.visit(hrefFor(next), inPlace);
    const current = options.find((option) => option.value === value);
    const triggerClassName = cn(pill, current && activePill);

    if (options.length > SEARCH_FROM) {
        return (
            <SearchMenu
                icon={Icon}
                label={label}
                allLabel={allLabel}
                options={options}
                current={current}
                triggerClassName={triggerClassName}
                onChoose={visit}
            />
        );
    }

    return (
        <DropdownMenu>
            <DropdownMenuTrigger className={triggerClassName}>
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
            </DropdownMenuTrigger>
            <DropdownMenuContent align="start" className="max-w-72">
                <DropdownMenuItem onSelect={() => visit(null)}>
                    <Check className={cn(value !== null && 'invisible')} />
                    {allLabel}
                </DropdownMenuItem>
                <DropdownMenuSeparator />
                {options.map((option) => (
                    <DropdownMenuItem key={option.value} onSelect={() => visit(option.value)}>
                        <Check className={cn(option.value !== value && 'invisible')} />
                        <span className="truncate">{option.label}</span>
                    </DropdownMenuItem>
                ))}
            </DropdownMenuContent>
        </DropdownMenu>
    );
}

function TagPills({
    tags,
    active,
    hrefFor,
}: {
    tags: Tag[];
    active: string | null;
    hrefFor: (tag: string | null) => string;
}) {
    const options: { name: string | null; tag?: Tag }[] = [
        { name: null },
        ...tags.map((tag) => ({ name: tag.name, tag })),
    ];

    return options.map(({ name, tag }) => {
        const isActive = name === active;

        return (
            <li key={name ?? ''}>
                <Link
                    href={hrefFor(name)}
                    preserveScroll
                    preserveState
                    aria-current={isActive ? 'page' : undefined}
                    className={cn(
                        pill,
                        isActive && 'border-transparent text-foreground',
                        isActive && (tag ? tagChipColors[tag.color] : 'bg-brand-soft text-brand'),
                    )}
                >
                    {tag && (
                        <span aria-hidden className={cn('size-2 rounded-full bg-current', tagTextColors[tag.color])} />
                    )}
                    {name ?? t('monitors.tags.all')}
                </Link>
            </li>
        );
    });
}
