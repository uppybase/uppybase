import { CornerDownRight, Plus, TriangleAlert } from 'lucide-react';
import type { KeyboardEvent, ReactNode } from 'react';

import { categoryStyles, nodeIcons } from '@/components/automations/node-meta';
import { categoryOf, definitionOf, handleLabel, nodeTitle, plural, summarizeNode, walk } from '@/lib/automations';
import { t } from '@/lib/i18n';
import { cn } from '@/lib/utils';
import type { EditorOptions, Graph, GraphIssue, GraphNode, NodeDefinition } from '@/types/automations';

interface Props {
    graph: Graph;
    catalog: NodeDefinition[];
    options: EditorOptions;
    issues: GraphIssue[];
    selected: string | null;
    onSelect: (id: string) => void;
    onAddFrom?: (nodeId: string, handle: string, anchor: DOMRect) => void;
}

/** The flow as an indented outline: the same steps as the canvas, reachable with the keyboard alone. */
export function FlowOutline({ graph, catalog, options, issues, selected, onSelect, onAddFrom }: Props) {
    const reachable = new Set(walk(graph).map((node) => node.id));
    const trigger = graph.nodes.find((node) => categoryOf(node.type) === 'trigger');
    const loose = graph.nodes.filter((node) => !reachable.has(node.id));
    const rendered = new Set<string>();

    function onKeyDown(event: KeyboardEvent<HTMLDivElement>) {
        if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp' && event.key !== 'Home' && event.key !== 'End') {
            return;
        }

        const items = [...event.currentTarget.querySelectorAll<HTMLElement>('[data-outline-item]')];
        const index = items.indexOf(document.activeElement as HTMLElement);
        const next =
            event.key === 'Home'
                ? 0
                : event.key === 'End'
                  ? items.length - 1
                  : Math.min(items.length - 1, Math.max(0, index + (event.key === 'ArrowDown' ? 1 : -1)));

        event.preventDefault();
        items[next]?.focus();
    }

    function item(node: GraphNode): ReactNode {
        rendered.add(node.id);

        const definition = definitionOf(catalog, node.type);
        const handles = definition?.handles ?? [];
        const isBranching = handles.length > 1 || (handles.length === 1 && handles[0].id !== 'next');

        return (
            <li key={node.id}>
                <Row
                    node={node}
                    options={options}
                    issues={issues}
                    selected={selected === node.id}
                    onSelect={onSelect}
                />
                {handles.length > 0 && (
                    <ul className={cn('mt-1 grid gap-1', isBranching ? 'ml-4 border-l pl-4' : '')}>
                        {handles.map((handle) => {
                            const targets = graph.edges
                                .filter((edge) => edge.source === node.id && edge.source_handle === handle.id)
                                .map((edge) => graph.nodes.find((candidate) => candidate.id === edge.target))
                                .filter((target): target is GraphNode => Boolean(target));

                            return (
                                <li key={handle.id} className="grid gap-1">
                                    {isBranching && (
                                        <span className="mt-1 font-mono text-[11px] text-muted-foreground">
                                            {t('automations.outline.branch', { handle: handleLabel(handle.id) })}
                                        </span>
                                    )}
                                    <ul className="grid gap-1">
                                        {targets.map((target) =>
                                            rendered.has(target.id) ? (
                                                <li key={target.id}>
                                                    <button
                                                        type="button"
                                                        data-outline-item
                                                        onClick={() => onSelect(target.id)}
                                                        className="flex items-center gap-2 rounded-md px-2 py-1 text-sm text-muted-foreground outline-none hover:text-foreground focus-visible:ring-[3px] focus-visible:ring-ring/50"
                                                    >
                                                        <CornerDownRight className="size-3.5" />
                                                        {t('automations.outline.continues', {
                                                            name: nodeTitle(target.type),
                                                        })}
                                                    </button>
                                                </li>
                                            ) : (
                                                item(target)
                                            ),
                                        )}
                                        {targets.length === 0 && onAddFrom && (
                                            <li>
                                                <button
                                                    type="button"
                                                    data-outline-item
                                                    onClick={(event) =>
                                                        onAddFrom(
                                                            node.id,
                                                            handle.id,
                                                            event.currentTarget.getBoundingClientRect(),
                                                        )
                                                    }
                                                    className="flex items-center gap-2 rounded-md border border-dashed px-3 py-1.5 text-sm text-muted-foreground outline-none hover:border-brand hover:text-brand focus-visible:ring-[3px] focus-visible:ring-ring/50"
                                                >
                                                    <Plus className="size-3.5" /> {t('automations.outline.add')}
                                                </button>
                                            </li>
                                        )}
                                    </ul>
                                </li>
                            );
                        })}
                    </ul>
                )}
            </li>
        );
    }

    return (
        <div onKeyDown={onKeyDown} className="mx-auto grid max-w-2xl gap-8 px-6 py-8">
            {trigger ? (
                <ol aria-label={t('automations.outline.label')} className="grid gap-1">
                    {item(trigger)}
                </ol>
            ) : (
                <p className="text-sm text-muted-foreground">{t('automations.outline.noTrigger')}</p>
            )}
            {loose.length > 0 && (
                <section className="grid gap-2">
                    <h3 className="text-xs font-medium tracking-wide text-subtle uppercase">
                        {t('automations.outline.loose')}
                    </h3>
                    <ul className="grid gap-1">
                        {loose.map((node) => (
                            <li key={node.id}>
                                <Row
                                    node={node}
                                    options={options}
                                    issues={issues}
                                    selected={selected === node.id}
                                    onSelect={onSelect}
                                />
                            </li>
                        ))}
                    </ul>
                </section>
            )}
        </div>
    );
}

function Row({
    node,
    options,
    issues,
    selected,
    onSelect,
}: {
    node: GraphNode;
    options: EditorOptions;
    issues: GraphIssue[];
    selected: boolean;
    onSelect: (id: string) => void;
}) {
    const Icon = nodeIcons[node.type];
    const category = categoryOf(node.type);
    const count = issues.filter((issue) => issue.node_id === node.id).length;

    return (
        <button
            type="button"
            data-outline-item
            aria-current={selected || undefined}
            onClick={() => onSelect(node.id)}
            className={cn(
                'flex w-full items-center gap-3 rounded-lg border bg-card px-3 py-2 text-left outline-none hover:border-border-strong focus-visible:ring-[3px] focus-visible:ring-ring/50',
                selected && 'border-brand ring-2 ring-brand/30 hover:border-brand',
            )}
        >
            <span
                className={cn(
                    'flex size-7 shrink-0 items-center justify-center rounded-md',
                    categoryStyles[category].tile,
                )}
            >
                <Icon className="size-3.5" />
            </span>
            <span className="grid min-w-0 flex-1">
                <span className="truncate text-sm font-medium">{nodeTitle(node.type)}</span>
                <span className="truncate text-xs text-muted-foreground">{summarizeNode(node, options)}</span>
            </span>
            {count > 0 && (
                <span className="flex items-center gap-1 text-xs text-destructive">
                    <TriangleAlert className="size-3.5" />
                    {plural('automations.issues.count', count)}
                </span>
            )}
        </button>
    );
}
