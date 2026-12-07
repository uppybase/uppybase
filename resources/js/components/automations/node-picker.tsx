import { Command } from 'cmdk';
import { PanelLeftClose, PanelLeftOpen, Search } from 'lucide-react';
import { useState, type DragEvent } from 'react';

import { nodeDragType } from '@/components/automations/flow-canvas';
import { categoryStyles, nodeIcons } from '@/components/automations/node-meta';
import { Button } from '@/components/ui/button';
import { WithTooltip } from '@/components/ui/tooltip';
import { categoryOrder, nodeDescription, nodeTitle } from '@/lib/automations';
import { t } from '@/lib/i18n';
import { cn } from '@/lib/utils';
import type { NodeDefinition, NodeType } from '@/types/automations';

/**
 * Plain word matching, title first: cmdk's fuzzy default ranks "Check a condition" above "Remind until resolved"
 * for "remind", because the letters appear in order somewhere in its description.
 */
function matchStep(_value: string, search: string, keywords: string[] = []): number {
    const [title = '', description = ''] = keywords.map((keyword) => keyword.toLowerCase());
    const words = search.toLowerCase().split(/\s+/).filter(Boolean);

    if (words.every((word) => title.includes(word))) {
        return title.startsWith(words[0] ?? '') ? 1 : 0.8;
    }

    return words.every((word) => `${title} ${description}`.includes(word)) ? 0.4 : 0;
}

/** The searchable list behind every "+": only the steps that fit where it was opened. */
export function NodePicker({
    definitions,
    heading,
    onPick,
}: {
    definitions: NodeDefinition[];
    heading?: string;
    onPick: (type: NodeType) => void;
}) {
    return (
        <Command
            loop
            label={t('automations.picker.label')}
            filter={matchStep}
            className="flex max-h-[min(26rem,70vh)] flex-col"
        >
            <div className="flex items-center gap-2 border-b px-3">
                <Search className="size-4 shrink-0 text-muted-foreground" />
                <Command.Input
                    autoFocus
                    placeholder={heading ?? t('automations.picker.placeholder')}
                    className="h-10 w-full bg-transparent text-sm outline-none placeholder:text-muted-foreground"
                />
            </div>
            <Command.List className="overflow-y-auto p-1.5">
                <Command.Empty className="py-6 text-center text-sm text-muted-foreground">
                    {t('automations.picker.empty')}
                </Command.Empty>
                {categoryOrder.map((category) => {
                    const items = definitions.filter((definition) => definition.category === category);

                    if (items.length === 0) {
                        return null;
                    }

                    return (
                        <Command.Group
                            key={category}
                            heading={t(`automations.categories.${category}`)}
                            className="[&_[cmdk-group-heading]]:px-2 [&_[cmdk-group-heading]]:pt-2 [&_[cmdk-group-heading]]:pb-1 [&_[cmdk-group-heading]]:text-[11px] [&_[cmdk-group-heading]]:font-medium [&_[cmdk-group-heading]]:tracking-wide [&_[cmdk-group-heading]]:text-subtle [&_[cmdk-group-heading]]:uppercase"
                        >
                            {items.map((definition) => {
                                const Icon = nodeIcons[definition.type];

                                return (
                                    <Command.Item
                                        key={definition.type}
                                        value={definition.type}
                                        keywords={[nodeTitle(definition.type), nodeDescription(definition.type)]}
                                        onSelect={() => onPick(definition.type)}
                                        className="flex cursor-default items-start gap-3 rounded-md px-2 py-2 outline-none select-none data-[selected=true]:bg-brand-soft"
                                    >
                                        <span
                                            className={cn(
                                                'flex size-7 shrink-0 items-center justify-center rounded-md',
                                                categoryStyles[definition.category].tile,
                                            )}
                                        >
                                            <Icon className="size-3.5" />
                                        </span>
                                        <span className="grid min-w-0 gap-0.5">
                                            <span className="text-sm font-medium">{nodeTitle(definition.type)}</span>
                                            <span className="line-clamp-2 text-xs text-muted-foreground">
                                                {nodeDescription(definition.type)}
                                            </span>
                                        </span>
                                    </Command.Item>
                                );
                            })}
                        </Command.Group>
                    );
                })}
            </Command.List>
        </Command>
    );
}

/** The steps along the left edge: drag one onto the canvas, or click to add it after the selected step. */
export function NodePalette({
    catalog,
    hasTrigger,
    collapsed,
    onToggle,
    onPick,
}: {
    catalog: NodeDefinition[];
    hasTrigger: boolean;
    collapsed: boolean;
    onToggle: () => void;
    onPick: (type: NodeType) => void;
}) {
    const [query, setQuery] = useState('');
    const matches = (definition: NodeDefinition) =>
        `${nodeTitle(definition.type)} ${nodeDescription(definition.type)}`
            .toLowerCase()
            .includes(query.trim().toLowerCase());

    function onDragStart(event: DragEvent, type: NodeType) {
        event.dataTransfer.setData(nodeDragType, type);
        event.dataTransfer.effectAllowed = 'move';
    }

    const isAvailable = (definition: NodeDefinition) => definition.category !== 'trigger' || !hasTrigger;

    if (collapsed) {
        return (
            <nav
                aria-label={t('automations.palette.label')}
                className="flex w-12 shrink-0 flex-col items-center gap-1 border-r bg-card py-2"
            >
                <WithTooltip label={t('automations.palette.expand')} side="right">
                    <Button
                        variant="ghost"
                        size="icon-sm"
                        onClick={onToggle}
                        aria-label={t('automations.palette.expand')}
                    >
                        <PanelLeftOpen />
                    </Button>
                </WithTooltip>
                <div className="my-1 h-px w-6 bg-border" />
                {catalog.filter(isAvailable).map((definition) => {
                    const Icon = nodeIcons[definition.type];

                    return (
                        <WithTooltip key={definition.type} label={nodeTitle(definition.type)} side="right">
                            <button
                                type="button"
                                draggable
                                onDragStart={(event) => onDragStart(event, definition.type)}
                                onClick={() => onPick(definition.type)}
                                aria-label={nodeTitle(definition.type)}
                                className={cn(
                                    'flex size-8 cursor-grab items-center justify-center rounded-md outline-none hover:ring-1 hover:ring-border-strong focus-visible:ring-[3px] focus-visible:ring-ring/50 active:cursor-grabbing',
                                    categoryStyles[definition.category].tile,
                                )}
                            >
                                <Icon className="size-4" />
                            </button>
                        </WithTooltip>
                    );
                })}
            </nav>
        );
    }

    return (
        <nav aria-label={t('automations.palette.label')} className="flex w-64 shrink-0 flex-col border-r bg-card">
            <div className="flex items-center gap-1 border-b p-2">
                <div className="relative flex-1">
                    <Search className="pointer-events-none absolute top-1/2 left-2.5 size-3.5 -translate-y-1/2 text-muted-foreground" />
                    <input
                        value={query}
                        onChange={(event) => setQuery(event.target.value)}
                        placeholder={t('automations.palette.search')}
                        aria-label={t('automations.palette.search')}
                        className="h-8 w-full rounded-md bg-transparent pr-2 pl-8 text-sm outline-none placeholder:text-muted-foreground focus-visible:bg-accent"
                    />
                </div>
                <WithTooltip label={t('automations.palette.collapse')}>
                    <Button
                        variant="ghost"
                        size="icon-sm"
                        onClick={onToggle}
                        aria-label={t('automations.palette.collapse')}
                    >
                        <PanelLeftClose />
                    </Button>
                </WithTooltip>
            </div>
            <div className="min-h-0 flex-1 overflow-y-auto p-2">
                {categoryOrder.map((category) => {
                    const items = catalog.filter(
                        (definition) => definition.category === category && matches(definition),
                    );

                    if (items.length === 0) {
                        return null;
                    }

                    return (
                        <section key={category} className="mb-3">
                            <h3 className="px-2 pt-1 pb-1.5 text-[11px] font-medium tracking-wide text-subtle uppercase">
                                {t(`automations.categories.${category}`)}
                            </h3>
                            <ul className="grid gap-0.5">
                                {items.map((definition) => {
                                    const Icon = nodeIcons[definition.type];
                                    const available = isAvailable(definition);

                                    return (
                                        <li key={definition.type}>
                                            <button
                                                type="button"
                                                draggable={available}
                                                disabled={!available}
                                                onDragStart={(event) => onDragStart(event, definition.type)}
                                                onClick={() => onPick(definition.type)}
                                                title={
                                                    available
                                                        ? t('automations.palette.hint')
                                                        : t('automations.palette.oneTrigger')
                                                }
                                                className="group flex w-full cursor-grab items-center gap-2.5 rounded-md px-2 py-1.5 text-left outline-none hover:bg-accent focus-visible:bg-accent focus-visible:ring-[3px] focus-visible:ring-ring/50 active:cursor-grabbing disabled:cursor-not-allowed disabled:opacity-45 disabled:hover:bg-transparent"
                                            >
                                                <span
                                                    className={cn(
                                                        'flex size-7 shrink-0 items-center justify-center rounded-md',
                                                        categoryStyles[definition.category].tile,
                                                    )}
                                                >
                                                    <Icon className="size-3.5" />
                                                </span>
                                                <span className="min-w-0 truncate text-sm">
                                                    {nodeTitle(definition.type)}
                                                </span>
                                            </button>
                                        </li>
                                    );
                                })}
                            </ul>
                        </section>
                    );
                })}
            </div>
            <p className="border-t px-3 py-2.5 text-xs text-muted-foreground">{t('automations.palette.footer')}</p>
        </nav>
    );
}
