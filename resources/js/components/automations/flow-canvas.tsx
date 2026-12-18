import { WithTooltip } from '@/components/ui/tooltip';
import '@xyflow/react/dist/base.css';

import {
    Background,
    BackgroundVariant,
    BaseEdge,
    EdgeLabelRenderer,
    getSmoothStepPath,
    Handle,
    Position,
    ReactFlow,
    type Connection,
    type Edge,
    type EdgeChangeset,
    type EdgeProps,
    type FinalConnectionState,
    type Node,
    type NodeChangeset,
    type NodeProps,
} from '@xyflow/react';
import { CircleCheck, CircleDashed, CircleX, Clock, Hand, LoaderCircle, Plus, TriangleAlert, X } from 'lucide-react';
import {
    createContext,
    memo,
    useCallback,
    useContext,
    useEffect,
    useMemo,
    useRef,
    useState,
    type DragEvent,
    type MouseEvent as ReactMouseEvent,
    type ReactNode,
} from 'react';

import { categoryStyles, nodeIcons, stepStyles } from '@/components/automations/node-meta';
import {
    canConnect,
    categoryOf,
    definitionOf,
    describeOutput,
    heldText,
    handleLabel,
    hasCustomMessage,
    nodeTitle,
    nodeWidth,
    openHandles,
    summarizeNode,
    traceView,
    type TraceView,
} from '@/lib/automations';
import { t, type MessageKey } from '@/lib/i18n';
import { cn } from '@/lib/utils';
import type {
    EditorOptions,
    Graph,
    GraphIssue,
    GraphNode,
    NodeDefinition,
    NodeType,
    RunTrace,
    StepStatus,
} from '@/types/automations';

export type FlowNode = Node<{ node: GraphNode }, 'flow'>;
type FlowEdge = Edge<{ handle: string }, 'flow'>;

export type Sizes = Record<string, { width: number; height: number } | undefined>;

export interface Selection {
    nodes: string[];
    edges: string[];
}

/** What the canvas may change; without it the canvas only shows the flow. */
export interface CanvasEditor {
    selection: Selection;
    onSelectionChange: (selection: Selection) => void;
    onMove: (positions: Record<string, { x: number; y: number }>, dragging: boolean) => void;
    onConnect: (source: string, handle: string, target: string) => void;
    /** A "+" on an open output, or a connection dropped on empty canvas (with where it was dropped). */
    onAddFrom: (nodeId: string, handle: string, anchor: DOMRect, at?: { x: number; y: number }) => void;
    onInsertOn: (edgeId: string, anchor: DOMRect) => void;
    onDeleteEdge: (edgeId: string) => void;
    onDrop: (type: NodeType, at: { x: number; y: number }) => void;
    onSizes: (sizes: Sizes) => void;
    screenToFlow: (point: { x: number; y: number }) => { x: number; y: number };
}

interface CanvasContextValue {
    graph: Graph;
    catalog: NodeDefinition[];
    options: EditorOptions;
    issues: Map<string, GraphIssue[]>;
    trace: TraceView | null;
    active: string | null;
    editor: CanvasEditor | null;
    hoveredEdge: string | null;
    setHoveredEdge: (id: string | null) => void;
    compact: boolean;
}

const CanvasContext = createContext<CanvasContextValue | null>(null);

function useCanvas() {
    return useContext(CanvasContext)!;
}

export const nodeDragType = 'application/x-uppybase-node';

interface Props {
    graph: Graph;
    catalog: NodeDefinition[];
    options: EditorOptions;
    issues?: GraphIssue[];
    trace?: RunTrace | null;
    /** The step a trace that is playing back is at. */
    active?: string | null;
    editor?: CanvasEditor | null;
    /** A small read-only picture of the flow, as on the template cards. */
    compact?: boolean;
    /** Highlights one node, such as the step picked in a run's timeline. */
    focused?: string | null;
    onNodeClick?: (id: string) => void;
    children?: ReactNode;
}

export function FlowCanvas({
    graph,
    catalog,
    options,
    issues = [],
    trace = null,
    active = null,
    editor = null,
    compact = false,
    focused = null,
    onNodeClick,
    children,
}: Props) {
    const [sizes, setSizes] = useState<Sizes>({});
    const [hoveredEdge, setHoveredEdge] = useState<string | null>(null);
    const view = useMemo(() => (trace ? traceView(graph, trace) : null), [graph, trace]);
    const selectedNodes = editor?.selection.nodes;
    const selectedEdges = editor?.selection.edges;

    const issuesByNode = useMemo(() => {
        const map = new Map<string, GraphIssue[]>();

        issues.forEach((issue) => {
            if (issue.node_id) {
                map.set(issue.node_id, [...(map.get(issue.node_id) ?? []), issue]);
            }
        });

        return map;
    }, [issues]);

    const nodes = useMemo<FlowNode[]>(
        () =>
            graph.nodes.map((node) => ({
                id: node.id,
                type: 'flow',
                position: node.position,
                data: { node },
                selected: (selectedNodes ?? (focused ? [focused] : [])).includes(node.id),
                measured: sizes[node.id],
                connectable: Boolean(editor),
                deletable: false,
            })),
        [graph.nodes, selectedNodes, focused, sizes, editor],
    );

    const edges = useMemo<FlowEdge[]>(
        () =>
            graph.edges.map((edge) => ({
                id: edge.id,
                type: 'flow',
                source: edge.source,
                sourceHandle: edge.source_handle,
                target: edge.target,
                targetHandle: 'in',
                data: { handle: edge.source_handle },
                selected: selectedEdges?.includes(edge.id) ?? false,
                deletable: false,
            })),
        [graph.edges, selectedEdges],
    );

    const sizesRef = useRef(sizes);
    sizesRef.current = sizes;
    const onSizes = editor?.onSizes;

    useEffect(() => {
        onSizes?.(sizes);
    }, [sizes, onSizes]);

    const onNodesChange = useCallback(
        (changes: NodeChangeset<FlowNode>) => {
            const measured: Sizes = {};
            const moved: Record<string, { x: number; y: number }> = {};
            let dragging = false;
            let selection: Selection | null = null;

            for (const change of changes) {
                if (change.type === 'dimensions' && change.dimensions) {
                    measured[change.id] = change.dimensions;
                } else if (change.type === 'position' && change.position) {
                    moved[change.id] = change.position;
                    dragging ||= Boolean(change.dragging);
                } else if (change.type === 'select' && editor) {
                    selection ??= { ...editor.selection };
                    selection.nodes = change.selected
                        ? [...new Set([...selection.nodes, change.id])]
                        : selection.nodes.filter((id) => id !== change.id);
                }
            }

            if (Object.keys(measured).length > 0) {
                setSizes((current) => ({ ...current, ...measured }));
            }

            if (editor && Object.keys(moved).length > 0) {
                editor.onMove(moved, dragging);
            }

            if (editor && selection) {
                editor.onSelectionChange(selection);
            }
        },
        [editor],
    );

    const onEdgesChange = useCallback(
        (changes: EdgeChangeset<FlowEdge>) => {
            if (!editor) {
                return;
            }

            let selection: Selection | null = null;

            for (const change of changes) {
                if (change.type === 'select') {
                    selection ??= { ...editor.selection };
                    selection.edges = change.selected
                        ? [...new Set([...selection.edges, change.id])]
                        : selection.edges.filter((id) => id !== change.id);
                }
            }

            if (selection) {
                editor.onSelectionChange(selection);
            }
        },
        [editor],
    );

    const isValidConnection = useCallback(
        (connection: Connection | FlowEdge) =>
            Boolean(connection.sourceHandle) &&
            canConnect(graph, catalog, connection.source, connection.sourceHandle!, connection.target),
        [graph, catalog],
    );

    const onConnectEnd = useCallback(
        (event: MouseEvent | TouchEvent, state: FinalConnectionState) => {
            if (!editor || state.isValid || !state.fromNode || !state.fromHandle?.id || state.toNode) {
                return;
            }

            const point = 'changedTouches' in event ? event.changedTouches[0] : event;
            const at = editor.screenToFlow({ x: point.clientX, y: point.clientY });

            editor.onAddFrom(
                state.fromNode.id,
                state.fromHandle.id,
                new DOMRect(point.clientX, point.clientY, 0, 0),
                at,
            );
        },
        [editor],
    );

    function onDragOver(event: DragEvent) {
        if (editor && event.dataTransfer.types.includes(nodeDragType)) {
            event.preventDefault();
            event.dataTransfer.dropEffect = 'move';
        }
    }

    function onDrop(event: DragEvent) {
        const type = event.dataTransfer.getData(nodeDragType) as NodeType;

        if (editor && type) {
            event.preventDefault();
            editor.onDrop(type, editor.screenToFlow({ x: event.clientX, y: event.clientY }));
        }
    }

    const context = useMemo<CanvasContextValue>(
        () => ({
            graph,
            catalog,
            options,
            issues: issuesByNode,
            trace: view,
            active,
            editor,
            hoveredEdge,
            setHoveredEdge,
            compact,
        }),
        [graph, catalog, options, issuesByNode, view, active, editor, hoveredEdge, compact],
    );

    return (
        <CanvasContext.Provider value={context}>
            <ReactFlow<FlowNode, FlowEdge>
                nodes={nodes}
                edges={edges}
                nodeTypes={nodeTypes}
                edgeTypes={edgeTypes}
                onNodesChange={onNodesChange}
                onEdgesChange={onEdgesChange}
                onConnect={(connection) =>
                    connection.sourceHandle &&
                    editor?.onConnect(connection.source, connection.sourceHandle, connection.target)
                }
                onConnectEnd={onConnectEnd}
                isValidConnection={isValidConnection}
                onNodeClick={(_event, node) => onNodeClick?.(node.id)}
                onEdgeMouseEnter={(_event, edge) => setHoveredEdge(edge.id)}
                onEdgeMouseLeave={() => setHoveredEdge(null)}
                onDragOver={onDragOver}
                onDrop={onDrop}
                fitView
                fitViewOptions={{ padding: compact ? '8%' : '10%', maxZoom: compact ? 0.75 : 1 }}
                minZoom={compact ? 0.05 : 0.2}
                maxZoom={1.75}
                nodesDraggable={Boolean(editor)}
                nodesConnectable={Boolean(editor)}
                elementsSelectable={Boolean(editor) || Boolean(onNodeClick)}
                deleteKeyCode={null}
                multiSelectionKeyCode={['Meta', 'Control', 'Shift']}
                selectionKeyCode="Shift"
                zoomOnDoubleClick={false}
                panOnScroll={!compact}
                panOnDrag={!compact}
                zoomOnScroll={false}
                zoomOnPinch={!compact}
                preventScrolling={!compact}
                nodesFocusable={!compact}
                edgesFocusable={Boolean(editor)}
                connectionLineStyle={{ stroke: 'var(--brand)', strokeWidth: 1.5, strokeDasharray: '5 4' }}
                proOptions={{ hideAttribution: compact }}
                className={cn('automation-flow', compact && 'pointer-events-none')}
            >
                {!compact && (
                    <Background variant={BackgroundVariant.Dots} gap={20} size={1.2} color="var(--border-strong)" />
                )}
                {children}
            </ReactFlow>
        </CanvasContext.Provider>
    );
}

// ---------------------------------------------------------------------------------------------
// Nodes
// ---------------------------------------------------------------------------------------------

const stepIcons: Record<StepStatus, typeof CircleCheck> = {
    succeeded: CircleCheck,
    waiting: Clock,
    failed: CircleX,
    skipped: CircleDashed,
};

const FlowNodeCard = memo(function FlowNodeCard({ data, selected }: NodeProps<FlowNode>) {
    const { graph, catalog, options, issues, trace, active, editor, compact } = useCanvas();
    const { node } = data;
    const definition = definitionOf(catalog, node.type);
    const category = categoryOf(node.type);
    const style = categoryStyles[category];
    const Icon = nodeIcons[node.type];
    const handles = definition?.handles ?? [];
    const open = editor ? openHandles(graph, catalog, node) : [];
    const nodeIssues = issues.get(node.id) ?? [];
    const step = trace?.steps.get(node.id);
    const isDimmed = trace !== null && !step;
    const isSingle = handles.length === 1 && handles[0].id === 'next';
    const isActive = active === node.id;
    const result = isActive ? undefined : step;
    const StepIcon = result ? stepIcons[result.status] : null;
    const output = result ? describeOutput(result.output) : [];
    const held = result ? heldText(result.output) : null;

    return (
        <div
            style={{ width: nodeWidth }}
            className={cn(
                'group/node relative rounded-xl border bg-card text-left shadow-sm transition-[box-shadow,opacity,border-color] duration-200',
                selected ? 'border-brand ring-2 ring-brand/30' : 'hover:border-border-strong',
                nodeIssues.length > 0 && !selected && 'border-destructive/50',
                isDimmed && 'opacity-40',
                step && 'shadow-md',
                isActive && 'flow-node-active border-brand',
            )}
        >
            {category !== 'trigger' && (
                <Handle
                    id="in"
                    type="target"
                    position={Position.Left}
                    isConnectable={Boolean(editor)}
                    className="flow-handle"
                />
            )}

            <div className="flex items-start gap-3 p-3">
                <span className={cn('flex size-8 shrink-0 items-center justify-center rounded-lg', style.tile)}>
                    <Icon className="size-4" />
                </span>
                <div className="min-w-0 flex-1">
                    <div className="flex items-center gap-1.5">
                        <span className={cn('text-[10px] font-semibold tracking-wider uppercase', style.text)}>
                            {t(`automations.categories.${category}`)}
                        </span>
                        {hasCustomMessage(node) && !compact && (
                            <span className="text-[10px] text-subtle">· {t('automations.node.customMessage')}</span>
                        )}
                    </div>
                    <div className="truncate text-[13px] leading-5 font-medium">{nodeTitle(node.type)}</div>
                    <div className="truncate text-xs text-muted-foreground" title={summarizeNode(node, options)}>
                        {summarizeNode(node, options)}
                    </div>
                    {output.length > 0 && (
                        <ul className="mt-1.5 grid gap-0.5 border-t pt-1.5 text-[11px] text-muted-foreground">
                            {output.map((line) => (
                                <li key={line} className="truncate" title={line}>
                                    {line}
                                </li>
                            ))}
                        </ul>
                    )}
                    {held && (
                        <p
                            className="mt-1.5 flex items-start gap-1 rounded-md bg-status-degraded/12 px-1.5 py-1 text-[11px] leading-4 font-medium text-status-degraded"
                            title={held}
                        >
                            <Hand className="mt-px size-3 shrink-0" />
                            <span className="line-clamp-2">{held}</span>
                        </p>
                    )}
                    {result?.error && <p className="mt-1 line-clamp-2 text-[11px] text-destructive">{result.error}</p>}
                </div>
            </div>

            {nodeIssues.length > 0 && !trace && (
                <WithTooltip
                    label={<span className="whitespace-pre-line">{nodeIssues.map(issueText).join('\n')}</span>}
                >
                    <span className="absolute -top-2 -right-2 flex h-5 items-center gap-1 rounded-full bg-destructive px-1.5 text-[11px] font-semibold text-white shadow-sm">
                        <TriangleAlert className="size-3" />
                        {nodeIssues.length}
                    </span>
                </WithTooltip>
            )}

            {isActive && (
                <span className="absolute -top-2.5 right-3 flex h-5 items-center gap-1 rounded-full border border-card bg-brand-soft px-2 text-[11px] font-medium text-brand shadow-sm backdrop-blur">
                    <LoaderCircle className="size-3 animate-spin" />
                    {t('automations.runs.status.running')}
                </span>
            )}

            {result && StepIcon && (
                <span
                    className={cn(
                        'absolute -top-2.5 right-3 flex h-5 items-center gap-1 rounded-full border border-card px-2 text-[11px] font-medium shadow-sm backdrop-blur animate-in duration-300 fade-in zoom-in-75',
                        stepStyles[result.status],
                    )}
                >
                    <StepIcon className="size-3" />
                    {t(`automations.steps.${result.status}`)}
                </span>
            )}

            {isSingle ? (
                <OutputHandle node={node} handle="next" isOpen={open.includes('next')} single />
            ) : (
                handles.length > 0 && (
                    <div className="grid gap-1 border-t px-3 py-2">
                        {handles.map((handle) => (
                            <div key={handle.id} className="relative flex h-5 items-center justify-end">
                                <span
                                    className={cn(
                                        'rounded-full border px-2 font-mono text-[10px] leading-4',
                                        handle.primary
                                            ? 'border-border-strong text-foreground'
                                            : 'border-dashed text-muted-foreground',
                                        result?.handle === handle.id && 'border-brand bg-brand-soft text-brand',
                                    )}
                                >
                                    {handleLabel(handle.id)}
                                </span>
                                <OutputHandle node={node} handle={handle.id} isOpen={open.includes(handle.id)} />
                            </div>
                        ))}
                    </div>
                )
            )}
        </div>
    );
});

function OutputHandle({
    node,
    handle,
    isOpen,
    single = false,
}: {
    node: GraphNode;
    handle: string;
    isOpen: boolean;
    single?: boolean;
}) {
    const { editor } = useCanvas();

    return (
        <>
            <Handle
                id={handle}
                type="source"
                position={Position.Right}
                isConnectable={Boolean(editor)}
                className={cn('flow-handle', !single && '-right-[13px]!')}
            />
            {editor && isOpen && (
                <WithTooltip label={t('automations.canvas.addAfter', { handle: handleLabel(handle) })}>
                    <button
                        type="button"
                        aria-label={t('automations.canvas.addAfter', { handle: handleLabel(handle) })}
                        onClick={(event) => {
                            event.stopPropagation();
                            editor.onAddFrom(node.id, handle, event.currentTarget.getBoundingClientRect());
                        }}
                        className={cn(
                            'nodrag nopan absolute top-1/2 flex size-5 -translate-y-1/2 items-center justify-center rounded-full border bg-card text-muted-foreground shadow-xs transition-[color,border-color,transform,opacity] outline-none hover:scale-110 hover:border-brand hover:text-brand focus-visible:ring-[3px] focus-visible:ring-ring/50',
                            'opacity-70 group-hover/node:opacity-100 focus-visible:opacity-100',
                            single ? '-right-9' : '-right-[46px]',
                        )}
                    >
                        <Plus className="size-3" />
                        <span
                            aria-hidden
                            className="absolute top-1/2 right-full h-px w-[18px] bg-border-strong"
                            style={{ marginRight: 1 }}
                        />
                    </button>
                </WithTooltip>
            )}
        </>
    );
}

export function issueText(issue: GraphIssue): string {
    const detail = issue.code === 'invalid_config' ? String(issue.params.detail ?? '') : '';
    const precise = `automations.issues.invalid.${detail}` as MessageKey;
    const key = (detail && t(precise) !== precise ? precise : `automations.issues.${issue.code}`) as MessageKey;
    const text = t(key, issue.params);

    return text === key ? t('automations.issues.unknown', { code: issue.code }) : text;
}

// ---------------------------------------------------------------------------------------------
// Edges
// ---------------------------------------------------------------------------------------------

function FlowEdgeLine({
    id,
    sourceX,
    sourceY,
    targetX,
    targetY,
    sourcePosition,
    targetPosition,
    data,
    selected,
}: EdgeProps<FlowEdge>) {
    const { editor, trace, hoveredEdge, setHoveredEdge } = useCanvas();
    const [path, labelX, labelY] = getSmoothStepPath({
        sourceX,
        sourceY,
        targetX,
        targetY,
        sourcePosition,
        targetPosition,
        borderRadius: 12,
        offset: 20,
    });
    const isTaken = trace?.takenEdges.has(id) ?? false;
    const isDimmed = trace !== null && !isTaken;
    const isHovered = hoveredEdge === id;
    const handle = data?.handle ?? 'next';
    const showControls = editor && (isHovered || selected);

    return (
        <>
            <BaseEdge
                id={id}
                path={path}
                interactionWidth={24}
                className={cn(isTaken && 'flow-edge-taken')}
                style={{
                    stroke: selected || isTaken || isHovered ? 'var(--brand)' : 'var(--border-strong)',
                    strokeWidth: isTaken || selected ? 2 : 1.5,
                    opacity: isDimmed ? 0.3 : 1,
                    transition: 'stroke 150ms, opacity 200ms',
                }}
            />
            <EdgeLabelRenderer>
                <div
                    className="nodrag nopan absolute"
                    style={{
                        transform: `translate(-50%, -50%) translate(${labelX}px, ${labelY}px)`,
                        pointerEvents: 'all',
                    }}
                    onMouseEnter={() => setHoveredEdge(id)}
                    onMouseLeave={() => setHoveredEdge(null)}
                >
                    {showControls ? (
                        <div className="flex items-center gap-0.5 rounded-full border bg-card p-0.5 shadow-md animate-in duration-150 fade-in zoom-in-90">
                            <WithTooltip label={t('automations.canvas.insert')}>
                                <button
                                    type="button"
                                    aria-label={t('automations.canvas.insert')}
                                    onClick={(event) =>
                                        editor.onInsertOn(id, event.currentTarget.getBoundingClientRect())
                                    }
                                    className="flex size-6 items-center justify-center rounded-full text-muted-foreground outline-none hover:bg-brand-soft hover:text-brand focus-visible:ring-[3px] focus-visible:ring-ring/50"
                                >
                                    <Plus className="size-3.5" />
                                </button>
                            </WithTooltip>
                            <WithTooltip label={t('automations.canvas.deleteEdge')}>
                                <button
                                    type="button"
                                    aria-label={t('automations.canvas.deleteEdge')}
                                    onClick={() => editor.onDeleteEdge(id)}
                                    className="flex size-6 items-center justify-center rounded-full text-muted-foreground outline-none hover:bg-destructive/10 hover:text-destructive focus-visible:ring-[3px] focus-visible:ring-ring/50"
                                >
                                    <X className="size-3.5" />
                                </button>
                            </WithTooltip>
                        </div>
                    ) : (
                        // The handle's pill already names short branches; a long edge gets its own label.
                        handle !== 'next' &&
                        Math.hypot(targetX - sourceX, targetY - sourceY) > 220 && (
                            <span
                                className={cn(
                                    'rounded-full border bg-background px-1.5 font-mono text-[10px] leading-4 text-muted-foreground transition-opacity',
                                    isTaken && 'border-brand text-brand',
                                    isDimmed && 'opacity-40',
                                )}
                            >
                                {handleLabel(handle)}
                            </span>
                        )
                    )}
                </div>
            </EdgeLabelRenderer>
        </>
    );
}

const nodeTypes = { flow: FlowNodeCard };
const edgeTypes = { flow: FlowEdgeLine };

/** Keeps a click on the canvas chrome from reaching the pane underneath. */
export function stopPane(event: ReactMouseEvent) {
    event.stopPropagation();
}
