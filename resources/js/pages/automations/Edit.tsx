import { Head, Link, router, usePage } from '@inertiajs/react';
import { MiniMap, Panel, ReactFlowProvider, useReactFlow, useViewport } from '@xyflow/react';
import {
    Eye,
    LayoutList,
    Map as MapIcon,
    Maximize,
    Minus,
    MonitorSmartphone,
    Plus,
    Redo2,
    Undo2,
    Wand2,
    Workflow,
    Zap,
} from 'lucide-react';
import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { toast } from 'sonner';

import {
    defaultFlowLimits,
    EditorTopBar,
    EnabledSwitch,
    type FlowSettings,
    IssuesButton,
    MoreMenu,
    NameField,
    PublishButton,
    SaveIndicator,
    SettingsPopover,
    TestButton,
    VersionsMenu,
    VersionStatus,
} from '@/components/automations/editor-top-bar';
import { FlowCanvas, type CanvasEditor, type Selection, type Sizes } from '@/components/automations/flow-canvas';
import { FlowOutline } from '@/components/automations/flow-outline';
import { Inspector } from '@/components/automations/inspector';
import { categoryStyles, nodeIcons } from '@/components/automations/node-meta';
import { NodePalette, NodePicker } from '@/components/automations/node-picker';
import { TestPanel, type TestRequest } from '@/components/automations/test-panel';
import { Segmented } from '@/components/segmented';
import { ThemeToggle } from '@/components/theme-toggle';
import { Button } from '@/components/ui/button';
import { Popover, PopoverAnchor, PopoverContent } from '@/components/ui/popover';
import { WithTooltip } from '@/components/ui/tooltip';
import { useAutosave } from '@/hooks/use-autosave';
import { useTracePlayback } from '@/hooks/use-trace-playback';
import { useGraphHistory } from '@/hooks/use-graph-history';
import { useMediaQuery } from '@/hooks/use-media-query';
import { EditorLayout } from '@/layouts/editor-layout';
import {
    canFollow,
    categoryOf,
    cloneNodes,
    createNode,
    definitionOf,
    freePosition,
    isAboutService,
    newEdgeId,
    nodeDescription,
    nodeTitle,
    openHandles,
    positionAfter,
    sameGraph,
    scopeKinds,
    shiftDownstream,
    triggerOf,
    variablesFor,
} from '@/lib/automations';
import { tidyPositions } from '@/lib/automations-layout';
import { t } from '@/lib/i18n';
import { cn } from '@/lib/utils';
import type {
    EditProps,
    Graph,
    GraphEdge,
    GraphNode,
    NodeConfigs,
    NodeDefinition,
    NodeType,
    RunTrace,
    TriggerType,
    Targets,
} from '@/types/automations';

type AddTarget =
    | { kind: 'after'; nodeId: string; handle: string; at?: { x: number; y: number } }
    | { kind: 'insert'; edgeId: string }
    | { kind: 'free'; at?: { x: number; y: number } };

type View = 'canvas' | 'list';

const clipboardKey = 'uppybase:automation-clipboard';
const isMac = typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.userAgent);

export default function Edit(props: EditProps) {
    return (
        <ReactFlowProvider>
            <Editor key={props.automation.id} {...props} />
        </ReactFlowProvider>
    );
}

Edit.layout = (page: ReactNode) => <EditorLayout>{page}</EditorLayout>;

function Editor({ automation, draft, published, versions, catalog, options, issues, test_run }: EditProps) {
    const flow = useReactFlow();
    const isWide = useMediaQuery('(min-width: 768px)');
    const errors = usePage().props.errors as Record<string, string | undefined>;
    const history = useGraphHistory(draft.graph);
    const { graph, change } = history;

    const [name, setName] = useState(automation.name);
    const [settings, setSettings] = useState<FlowSettings>({
        description: automation.description ?? '',
        stopOnResolve: draft.stop_on_resolve,
        // Servers from before the limits send neither field; a flow then starts with the defaults.
        maxAlertsPerRun:
            automation.max_alerts_per_run === undefined
                ? defaultFlowLimits.maxAlertsPerRun
                : automation.max_alerts_per_run,
        maxRunsPerHour:
            automation.max_runs_per_hour === undefined
                ? defaultFlowLimits.maxRunsPerHour
                : automation.max_runs_per_hour,
    });
    const [enabled, setEnabled] = useState(automation.enabled);
    const [selection, setSelection] = useState<Selection>({ nodes: [], edges: [] });
    const [panel, setPanel] = useState<'inspector' | 'test'>('inspector');
    const [view, setView] = useState<View>('canvas');
    const [paletteCollapsed, setPaletteCollapsed] = useState(false);
    const [showMinimap, setShowMinimap] = useState(false);
    const [adding, setAdding] = useState<{ target: AddTarget; anchor: DOMRect } | null>(null);
    const [trace, setTrace] = useState<RunTrace | null>(null);
    const [testing, setTesting] = useState(false);
    const [publishing, setPublishing] = useState(false);
    const [focused, setFocused] = useState<string | null>(null);
    const sizes = useRef<Sizes>({});
    const dragId = useRef<string | null>(null);

    const payload = useMemo(
        () => ({
            name,
            description: settings.description || null,
            stop_on_resolve: settings.stopOnResolve,
            max_alerts_per_run: settings.maxAlertsPerRun,
            max_runs_per_hour: settings.maxRunsPerHour,
            graph,
        }),
        [name, settings, graph],
    );
    const autosave = useAutosave(`/automations/${automation.id}`, payload, ['issues', 'draft', 'errors']);

    useEffect(() => setEnabled(automation.enabled), [automation.enabled]);

    const nodeIds = new Set(graph.nodes.map((node) => node.id));
    const liveIssues = issues.filter((issue) => issue.node_id === null || nodeIds.has(issue.node_id));
    const hasChanges =
        !published || !sameGraph(graph, published.graph) || settings.stopOnResolve !== published.stop_on_resolve;
    const trigger = triggerOf(graph);
    const variables = variablesFor(graph, catalog);
    const selectedNode =
        selection.nodes.length === 1 ? graph.nodes.find((node) => node.id === selection.nodes[0]) : undefined;
    const reachesNobody =
        !options.channels.some((channel) => channel.enabled) &&
        graph.nodes.some((node) => (node.config as { targets?: Targets }).targets?.kind === 'monitor_channels');
    const playback = useTracePlayback(trace);
    const isTraceView = trace !== null;
    const canEdit = isWide && !isTraceView;

    // ---------------------------------------------------------------------------------------------
    // Changing the graph
    // ---------------------------------------------------------------------------------------------

    const select = useCallback((nodes: string[], edges: string[] = []) => setSelection({ nodes, edges }), []);

    const updateConfig = useCallback(
        (id: string, config: NodeConfigs[NodeType], key: string) =>
            change(
                (current) => ({
                    ...current,
                    nodes: current.nodes.map((node) => (node.id === id ? { ...node, config } : node)),
                }),
                `config:${id}:${key}`,
            ),
        [change],
    );

    const removeElements = useCallback(
        (nodes: string[], edges: string[]) => {
            if (nodes.length === 0 && edges.length === 0) {
                return;
            }

            change((current) => ({
                ...current,
                nodes: current.nodes.filter((node) => !nodes.includes(node.id)),
                edges: current.edges.filter(
                    (edge) => !edges.includes(edge.id) && !nodes.includes(edge.source) && !nodes.includes(edge.target),
                ),
            }));
            select([]);
        },
        [change, select],
    );

    function definitionsFor(target: AddTarget) {
        if (target.kind === 'free') {
            return catalog.filter((definition) =>
                trigger ? definition.category !== 'trigger' : definition.category === 'trigger',
            );
        }

        if (target.kind === 'after') {
            const source = graph.nodes.find((node) => node.id === target.nodeId);

            return source ? catalog.filter((definition) => canFollow(definition, categoryOf(source.type))) : [];
        }

        const edge = graph.edges.find((candidate) => candidate.id === target.edgeId);
        const source = graph.nodes.find((node) => node.id === edge?.source);
        const next = graph.nodes.find((node) => node.id === edge?.target);
        const nextDefinition = next && definitionOf(catalog, next.type);

        return source && nextDefinition
            ? catalog.filter(
                  (definition) =>
                      canFollow(definition, categoryOf(source.type)) &&
                      definition.handles.length > 0 &&
                      canFollow(nextDefinition, definition.category),
              )
            : [];
    }

    function addNode(type: NodeType, target: AddTarget) {
        const definition = definitionOf(catalog, type);

        if (!definition) {
            return;
        }

        const placed = place(graph, definition, target);

        if (!placed) {
            return;
        }

        change(() => placed.graph);
        setAdding(null);
        select([placed.node.id]);
        setPanel('inspector');

        if (graph.nodes.length === 0) {
            requestAnimationFrame(() => void flow.fitView({ padding: '30%', maxZoom: 1, duration: 300 }));
        } else {
            requestAnimationFrame(() => revealNode(placed.node));
        }
    }

    /** Pans just enough to bring a node out from under the panels, keeping the zoom. */
    function revealNode(node: GraphNode) {
        const bounds = document.querySelector('[data-editor-main]')?.getBoundingClientRect();
        const size = sizes.current[node.id] ?? { width: 248, height: 84 };
        const topLeft = flow.flowToScreenPosition(node.position);
        const bottomRight = flow.flowToScreenPosition({
            x: node.position.x + size.width,
            y: node.position.y + size.height,
        });

        if (
            !bounds ||
            (topLeft.x >= bounds.left + 24 &&
                topLeft.y >= bounds.top + 24 &&
                bottomRight.x <= bounds.right - 24 &&
                bottomRight.y <= bounds.bottom - 24)
        ) {
            return;
        }

        void flow.setCenter(node.position.x + size.width / 2, node.position.y + size.height / 2, {
            zoom: flow.getZoom(),
            duration: 350,
        });
    }

    // The side panel takes its width from the canvas, so a step near the right edge would end up beside the view.
    const isPanelOpen = isWide && (panel === 'test' || Boolean(selectedNode));
    const revealSelected = useRef<() => void>(() => undefined);
    revealSelected.current = () => selectedNode && view === 'canvas' && revealNode(selectedNode);

    useEffect(() => {
        const frame = requestAnimationFrame(() => revealSelected.current());

        return () => cancelAnimationFrame(frame);
    }, [isPanelOpen, selectedNode?.id]);

    /** The graph with a new node of `definition` connected and placed where `target` says. */
    function place(
        current: Graph,
        definition: NodeDefinition,
        target: AddTarget,
    ): { graph: Graph; node: GraphNode } | null {
        if (target.kind === 'after') {
            const source = current.nodes.find((node) => node.id === target.nodeId);

            if (!source) {
                return null;
            }

            const handleIndex = Math.max(
                0,
                (definitionOf(catalog, source.type)?.handles ?? []).findIndex((handle) => handle.id === target.handle),
            );
            const position = target.at
                ? { x: Math.round(target.at.x), y: Math.round(target.at.y - 40) }
                : positionAfter(current, sizes.current, source, handleIndex);
            const node = createNode(current, definition, position);
            const edge: GraphEdge = {
                id: newEdgeId(current),
                source: source.id,
                source_handle: target.handle,
                target: node.id,
            };

            return { node, graph: { ...current, nodes: [...current.nodes, node], edges: [...current.edges, edge] } };
        }

        if (target.kind === 'insert') {
            const edge = current.edges.find((candidate) => candidate.id === target.edgeId);
            const next = current.nodes.find((node) => node.id === edge?.target);
            const handle = definition.handles.find((candidate) => candidate.primary) ?? definition.handles[0];

            if (!edge || !next || !handle) {
                return null;
            }

            const shifted = shiftDownstream(current, next.id);
            const node = createNode(shifted, definition, { ...next.position });
            const onward: GraphEdge = {
                id: newEdgeId(shifted),
                source: node.id,
                source_handle: handle.id,
                target: next.id,
            };

            return {
                node,
                graph: {
                    ...shifted,
                    nodes: [...shifted.nodes, node],
                    edges: [
                        ...shifted.edges.map((candidate) =>
                            candidate.id === edge.id ? { ...candidate, target: node.id } : candidate,
                        ),
                        onward,
                    ],
                },
            };
        }

        const node = createNode(
            current,
            definition,
            freePosition(current, sizes.current, target.at ?? viewportCenter()),
        );

        return { node, graph: { ...current, nodes: [...current.nodes, node] } };
    }

    function viewportCenter() {
        const bounds = document.querySelector('.automation-flow')?.getBoundingClientRect();

        return bounds
            ? flow.screenToFlowPosition({ x: bounds.left + bounds.width / 2, y: bounds.top + bounds.height / 2 })
            : { x: 0, y: 0 };
    }

    /** Cmd+K and palette clicks: after the selected step when there is one with room, else somewhere free. */
    function openAdd(anchor?: DOMRect) {
        const rect = anchor ?? centerRect();
        const node = selectedNode;
        const handle = node ? openHandles(graph, catalog, node)[0] : undefined;

        setAdding({
            target: node && handle ? { kind: 'after', nodeId: node.id, handle } : { kind: 'free' },
            anchor: rect,
        });
    }

    function addFromPalette(type: NodeType) {
        const node = selectedNode;
        const handle = node ? openHandles(graph, catalog, node)[0] : undefined;
        const definition = definitionOf(catalog, type);

        if (node && handle && definition && canFollow(definition, categoryOf(node.type))) {
            addNode(type, { kind: 'after', nodeId: node.id, handle });
        } else {
            addNode(type, { kind: 'free' });
        }
    }

    function centerRect() {
        const bounds = document.querySelector('[data-editor-main]')?.getBoundingClientRect();

        return new DOMRect((bounds?.left ?? 0) + (bounds?.width ?? 0) / 2, (bounds?.top ?? 0) + 120, 0, 0);
    }

    function copySelection() {
        const nodes = graph.nodes.filter(
            (node) => selection.nodes.includes(node.id) && categoryOf(node.type) !== 'trigger',
        );

        if (nodes.length === 0) {
            return;
        }

        const edges = graph.edges.filter(
            (edge) => selection.nodes.includes(edge.source) && selection.nodes.includes(edge.target),
        );

        try {
            localStorage.setItem(clipboardKey, JSON.stringify({ nodes, edges }));
        } catch {
            // Without storage, copying simply does nothing.
        }

        toast.success(t('automations.clipboard.copied', { count: nodes.length }));
    }

    function pasteNodes(source?: { nodes: GraphNode[]; edges: GraphEdge[] }) {
        let clip = source;

        if (!clip) {
            try {
                clip = JSON.parse(localStorage.getItem(clipboardKey) ?? 'null') ?? undefined;
            } catch {
                clip = undefined;
            }
        }

        const nodes =
            clip?.nodes.filter((node) => definitionOf(catalog, node.type) && categoryOf(node.type) !== 'trigger') ?? [];

        if (!clip || nodes.length === 0) {
            return;
        }

        const copies = cloneNodes(graph, nodes, clip.edges, { x: 40, y: 40 });

        change((current) => ({
            ...current,
            nodes: [...current.nodes, ...copies.nodes],
            edges: [...current.edges, ...copies.edges],
        }));
        select(copies.nodes.map((node) => node.id));
    }

    function duplicateSelection() {
        const nodes = graph.nodes.filter((node) => selection.nodes.includes(node.id));

        pasteNodes({ nodes, edges: graph.edges });
    }

    // What was picked stays when the new trigger can listen to it too...
    function configFor(node: GraphNode, type: NodeType): GraphNode['config'] {
        const { scope } = node.config as NodeConfigs[TriggerType];

        return scopeKinds(isAboutService(type)).includes(scope.kind) ? node.config : { scope: { kind: 'all' } };
    }

    function changeTriggerType(id: string, type: NodeType) {
        const definition = definitionOf(catalog, type);

        change((current) => ({
            ...current,
            nodes: current.nodes.map((node) =>
                node.id === id
                    ? { ...node, type, version: definition?.version ?? node.version, config: configFor(node, type) }
                    : node,
            ),
        }));
    }

    function focusNode(id: string) {
        const node = graph.nodes.find((candidate) => candidate.id === id);

        if (!node) {
            return;
        }

        if (isTraceView) {
            setFocused(id);
        } else {
            select([id]);
            setPanel('inspector');
        }

        if (view === 'canvas') {
            const size = sizes.current[id] ?? { width: 248, height: 84 };

            void flow.setCenter(node.position.x + size.width / 2, node.position.y + size.height / 2, {
                zoom: Math.max(flow.getZoom(), 0.9),
                duration: 400,
            });
        }
    }

    async function tidy() {
        const target = await tidyPositions(graph, catalog, sizes.current);
        const start = Object.fromEntries(graph.nodes.map((node) => [node.id, node.position]));
        const key = `drag:tidy-${Date.now()}`;
        const began = performance.now();
        const reduced = window.matchMedia('(prefers-reduced-motion: reduce)').matches;
        const duration = reduced ? 0 : 380;

        const frame = (now: number) => {
            const progress = duration === 0 ? 1 : Math.min(1, (now - began) / duration);
            const eased = 1 - (1 - progress) ** 3;

            change(
                (current) => ({
                    ...current,
                    nodes: current.nodes.map((node) => {
                        const from = start[node.id];
                        const to = target[node.id];

                        return from && to
                            ? {
                                  ...node,
                                  position: {
                                      x: Math.round(from.x + (to.x - from.x) * eased),
                                      y: Math.round(from.y + (to.y - from.y) * eased),
                                  },
                              }
                            : node;
                    }),
                }),
                key,
            );

            if (progress < 1) {
                requestAnimationFrame(frame);
            } else {
                // Fit once the last frame has rendered, so the view frames where the nodes ended up.
                setTimeout(() => void flow.fitView({ padding: '10%', maxZoom: 1, duration: 350 }), 32);
            }
        };

        requestAnimationFrame(frame);
    }

    // ---------------------------------------------------------------------------------------------
    // Talking to the server
    // ---------------------------------------------------------------------------------------------

    async function publish() {
        setPublishing(true);
        await autosave.flush();
        router.post(
            `/automations/${automation.id}/publication`,
            {},
            {
                preserveState: true,
                preserveScroll: true,
                onError: (failed) => toast.error(failed.graph ?? t('automations.publish.failed')),
                onFinish: () => setPublishing(false),
            },
        );
    }

    function toggleEnabled(next: boolean) {
        setEnabled(next);
        router.visit(`/automations/${automation.id}/activation`, {
            method: next ? 'post' : 'delete',
            preserveState: true,
            preserveScroll: true,
            only: ['automation'],
            onError: (failed) => {
                setEnabled(!next);
                toast.error(failed.enabled ?? t('automations.enabled.failed'));
            },
        });
    }

    async function restore(versionId: string) {
        await autosave.flush();
        router.post(
            `/automations/${automation.id}/versions/${versionId}/restoration`,
            {},
            {
                preserveState: true,
                preserveScroll: true,
                onSuccess: (page) => {
                    const restored = (page.props as unknown as EditProps).draft;

                    history.reset(restored.graph);
                    setSettings((current) => ({ ...current, stopOnResolve: restored.stop_on_resolve }));
                    autosave.adopt({
                        ...payload,
                        graph: restored.graph,
                        stop_on_resolve: restored.stop_on_resolve,
                    });
                    select([]);
                    requestAnimationFrame(() => void flow.fitView({ padding: '10%', maxZoom: 1, duration: 300 }));
                },
            },
        );
    }

    async function runTest(request: TestRequest) {
        setTesting(true);
        await autosave.flush();
        router.post(
            `/automations/${automation.id}/test-runs`,
            { ...request },
            {
                preserveState: true,
                preserveScroll: true,
                only: ['test_run'],
                onSuccess: (page) => {
                    const result = (page.props as unknown as EditProps).test_run;

                    if (result) {
                        setTrace(result);
                        setFocused(null);
                        select([]);
                        // The palette makes way for the trace, so the flow is fitted again once the canvas has its new width.
                        setTimeout(() => void flow.fitView({ padding: '10%', maxZoom: 1, duration: 300 }), 60);
                    }
                },
                onError: (failed) => toast.error(Object.values(failed)[0] ?? t('automations.test.failed')),
                onFinish: () => setTesting(false),
            },
        );
    }

    // A trace flashed by the server on a full reload (after a redirect) shows too.
    useEffect(() => {
        if (test_run) {
            setTrace(test_run);
            setPanel('test');
        }
    }, [test_run]);

    function exitTrace() {
        setTrace(null);
        setFocused(null);
    }

    // ---------------------------------------------------------------------------------------------
    // Keyboard
    // ---------------------------------------------------------------------------------------------

    const keyHandler = useRef<(event: KeyboardEvent) => void>(() => undefined);

    keyHandler.current = (event: KeyboardEvent) => {
        const target = event.target as HTMLElement;
        const isTyping = target.closest('input, textarea, select, [contenteditable="true"]') !== null;
        const hasLayer =
            document.querySelector('[data-radix-popper-content-wrapper], [role="dialog"], [role="alertdialog"]') !==
            null;
        const mod = event.metaKey || event.ctrlKey;
        const key = event.key.toLowerCase();

        if (key === 'escape' && !isTyping && !hasLayer) {
            if (isTraceView) {
                exitTrace();
            } else if (selection.nodes.length || selection.edges.length) {
                select([]);
            } else if (panel === 'test') {
                setPanel('inspector');
            }

            return;
        }

        if (isTyping || hasLayer || !canEdit) {
            return;
        }

        if (mod && key === 'z') {
            event.preventDefault();
            (event.shiftKey ? history.redo : history.undo)();
        } else if (mod && key === 'y') {
            event.preventDefault();
            history.redo();
        } else if (mod && key === 'k') {
            event.preventDefault();
            openAdd();
        } else if (mod && key === 'c') {
            copySelection();
        } else if (mod && key === 'v') {
            event.preventDefault();
            pasteNodes();
        } else if (mod && key === 'd') {
            event.preventDefault();
            duplicateSelection();
        } else if (mod && key === 'a') {
            event.preventDefault();
            select(
                graph.nodes.map((node) => node.id),
                graph.edges.map((edge) => edge.id),
            );
        } else if ((key === 'delete' || key === 'backspace') && !mod) {
            event.preventDefault();
            removeElements(selection.nodes, selection.edges);
        }
    };

    useEffect(() => {
        const listener = (event: KeyboardEvent) => keyHandler.current(event);

        window.addEventListener('keydown', listener);

        return () => window.removeEventListener('keydown', listener);
    }, []);

    // ---------------------------------------------------------------------------------------------
    // The canvas bindings
    // ---------------------------------------------------------------------------------------------

    const canvasEditor = useMemo<CanvasEditor | null>(
        () =>
            canEdit
                ? {
                      selection,
                      onSelectionChange: setSelection,
                      onMove: (positions, dragging) => {
                          if (dragging && !dragId.current) {
                              dragId.current = `drag:${Date.now()}`;
                          }

                          const key = dragging ? dragId.current : 'nudge';

                          if (!dragging) {
                              dragId.current = null;
                          }

                          change((current) => {
                              const moved = current.nodes.some((node) => {
                                  const to = positions[node.id];

                                  return to && (to.x !== node.position.x || to.y !== node.position.y);
                              });

                              return moved
                                  ? {
                                        ...current,
                                        nodes: current.nodes.map((node) =>
                                            positions[node.id]
                                                ? {
                                                      ...node,
                                                      position: {
                                                          x: Math.round(positions[node.id].x),
                                                          y: Math.round(positions[node.id].y),
                                                      },
                                                  }
                                                : node,
                                        ),
                                    }
                                  : current;
                          }, key);
                      },
                      onConnect: (source, handle, target) =>
                          change((current) => ({
                              ...current,
                              edges: [
                                  ...current.edges,
                                  { id: newEdgeId(current), source, source_handle: handle, target },
                              ],
                          })),
                      onAddFrom: (nodeId, handle, anchor, at) =>
                          setAdding({ target: { kind: 'after', nodeId, handle, at }, anchor }),
                      onInsertOn: (edgeId, anchor) => setAdding({ target: { kind: 'insert', edgeId }, anchor }),
                      onDeleteEdge: (edgeId) => removeElements([], [edgeId]),
                      onDrop: (type, at) => addNode(type, { kind: 'free', at }),
                      onSizes: (next) => {
                          sizes.current = next;
                      },
                      screenToFlow: (point) => flow.screenToFlowPosition(point),
                  }
                : null,
        // addNode reads the latest graph through `change`, so it is safe to keep the first binding of it.
        // eslint-disable-next-line react-hooks/exhaustive-deps
        [canEdit, selection, change, removeElements, flow],
    );

    const addDefinitions = adding ? definitionsFor(adding.target) : [];

    return (
        <>
            <Head title={name || t('automations.editor.untitled')} />

            <EditorTopBar>
                <NameField value={name} error={errors.name} readOnly={!isWide} onChange={setName} />
                <VersionStatus publishedNumber={published?.number ?? null} hasChanges={hasChanges} />
                <SaveIndicator state={autosave.state} onRetry={autosave.retry} />

                <div className="ml-auto flex items-center gap-1">
                    {isWide && (
                        <IssuesButton
                            issues={liveIssues}
                            nodes={graph.nodes}
                            reachesNobody={reachesNobody}
                            onFocus={focusNode}
                        />
                    )}
                    <EnabledSwitch
                        name={name}
                        enabled={enabled}
                        disabledReason={published ? null : t('automations.enabled.needsPublish')}
                        onChange={toggleEnabled}
                    />
                    <div className="mx-1 h-5 w-px bg-border max-sm:hidden" />
                    {isWide && (
                        <>
                            <VersionsMenu
                                versions={versions}
                                published={published?.number ?? null}
                                onRestore={(version) => void restore(version.id)}
                            />
                            <SettingsPopover settings={settings} onChange={setSettings} />
                            <MoreMenu
                                automationId={automation.id}
                                onArchive={() => router.delete(`/automations/${automation.id}`)}
                            />
                            <ThemeToggle />
                        </>
                    )}
                    {isWide && (
                        <div className="ml-1 flex items-center gap-2">
                            <TestButton
                                active={panel === 'test'}
                                onClick={() => {
                                    if (panel === 'test') {
                                        setPanel('inspector');
                                        exitTrace();
                                    } else {
                                        setPanel('test');
                                    }
                                }}
                            />
                            <PublishButton
                                issueCount={liveIssues.length}
                                hasChanges={hasChanges}
                                publishing={publishing}
                                onPublish={() => void publish()}
                            />
                        </div>
                    )}
                </div>
            </EditorTopBar>

            {!isWide && (
                <p className="flex items-center gap-2 border-b bg-surface-raised px-4 py-2 text-sm text-muted-foreground">
                    <MonitorSmartphone className="size-4 shrink-0" />
                    {t('automations.editor.narrow')}
                </p>
            )}

            <div className="flex min-h-0 flex-1">
                {canEdit && view === 'canvas' && (
                    <NodePalette
                        catalog={catalog}
                        hasTrigger={Boolean(trigger)}
                        collapsed={paletteCollapsed}
                        onToggle={() => setPaletteCollapsed((current) => !current)}
                        onPick={addFromPalette}
                    />
                )}

                <main data-editor-main className="relative min-w-0 flex-1 bg-background">
                    {view === 'canvas' ? (
                        <FlowCanvas
                            graph={graph}
                            catalog={catalog}
                            options={options}
                            issues={isTraceView ? [] : liveIssues}
                            trace={playback.trace}
                            active={playback.active}
                            editor={canvasEditor}
                            focused={focused}
                            onNodeClick={isTraceView ? setFocused : undefined}
                        >
                            <CanvasToolbar
                                canEdit={canEdit}
                                history={history}
                                showMinimap={showMinimap}
                                onToggleMinimap={() => setShowMinimap((current) => !current)}
                                onTidy={() => void tidy()}
                                hasNodes={graph.nodes.length > 0}
                            />
                            {showMinimap && (
                                <MiniMap
                                    pannable
                                    zoomable
                                    position="bottom-right"
                                    className="!mb-8"
                                    nodeBorderRadius={8}
                                    ariaLabel={t('automations.canvas.minimap')}
                                />
                            )}
                        </FlowCanvas>
                    ) : (
                        <div className="h-full overflow-y-auto">
                            <FlowOutline
                                graph={graph}
                                catalog={catalog}
                                options={options}
                                issues={liveIssues}
                                selected={selectedNode?.id ?? null}
                                onSelect={(id) => {
                                    select([id]);
                                    setPanel('inspector');
                                }}
                                onAddFrom={
                                    canEdit
                                        ? (nodeId, handle, anchor) =>
                                              setAdding({ target: { kind: 'after', nodeId, handle }, anchor })
                                        : undefined
                                }
                            />
                        </div>
                    )}

                    {isWide && (
                        <div className="absolute top-3 left-3 z-10">
                            <Segmented<View>
                                label={t('automations.view.label')}
                                value={view}
                                options={[
                                    { value: 'canvas', label: t('automations.view.canvas') },
                                    { value: 'list', label: t('automations.view.list') },
                                ]}
                                onChange={setView}
                            />
                        </div>
                    )}

                    {automation.origin === 'rule' && !isTraceView && (
                        <div
                            role="note"
                            className={cn(
                                'absolute top-3 left-1/2 z-10 flex max-w-[calc(100%-16rem)] -translate-x-1/2 items-center gap-3 rounded-full border bg-card py-1 pr-1 pl-4 text-sm shadow-sm',
                                hasChanges && 'border-status-degraded/50 bg-status-degraded/10',
                            )}
                        >
                            <Zap
                                className={cn('size-4 shrink-0', hasChanges ? 'text-status-degraded' : 'text-brand')}
                            />
                            <span
                                className="min-w-0 truncate"
                                title={t(hasChanges ? 'automations.editor.ruleChanged' : 'automations.editor.rule')}
                            >
                                {t(hasChanges ? 'automations.editor.ruleChanged' : 'automations.editor.rule')}
                            </span>
                            <Button size="xs" variant="outline" className="shrink-0 rounded-full" asChild>
                                <Link href={`/automations/${automation.id}/rule/edit`}>
                                    {t('automations.editor.editAsRule')}
                                </Link>
                            </Button>
                        </div>
                    )}

                    {isTraceView && (
                        <div className="absolute top-3 left-1/2 z-10 flex -translate-x-1/2 items-center gap-3 rounded-full border bg-card py-1 pr-1 pl-4 text-sm shadow-md animate-in fade-in slide-in-from-top-2">
                            <Eye className="size-4 text-brand" />
                            <span>{t('automations.test.viewing')}</span>
                            <Button size="xs" variant="outline" className="rounded-full" onClick={exitTrace}>
                                {t('automations.test.exit')}
                            </Button>
                        </div>
                    )}

                    {canEdit && view === 'canvas' && graph.nodes.length === 0 && (
                        <TriggerChooser
                            catalog={catalog}
                            onPick={(type) => addNode(type, { kind: 'free', at: { x: 0, y: 0 } })}
                        />
                    )}

                    <Popover open={adding !== null} onOpenChange={(open) => !open && setAdding(null)}>
                        {adding && (
                            <PopoverAnchor virtualRef={{ current: { getBoundingClientRect: () => adding.anchor } }} />
                        )}
                        <PopoverContent
                            side="right"
                            align="start"
                            className="w-80 p-0"
                            onOpenAutoFocus={(event) => event.preventDefault()}
                        >
                            {adding && (
                                <NodePicker
                                    definitions={addDefinitions}
                                    heading={
                                        adding.target.kind === 'insert'
                                            ? t('automations.picker.insert')
                                            : adding.target.kind === 'free' && !trigger
                                              ? t('automations.picker.trigger')
                                              : undefined
                                    }
                                    onPick={(type) => addNode(type, adding.target)}
                                />
                            )}
                        </PopoverContent>
                    </Popover>
                </main>

                {isWide && (panel === 'test' || selectedNode) && (
                    <div className="w-[22rem] shrink-0 border-l bg-card animate-in duration-200 fade-in slide-in-from-right-4 xl:w-96">
                        {panel === 'test' ? (
                            <TestPanel
                                graph={graph}
                                catalog={catalog}
                                options={options}
                                trace={playback.trace}
                                active={playback.active}
                                running={testing}
                                focused={focused}
                                onRun={(request) => void runTest(request)}
                                onFocus={focusNode}
                                onExit={exitTrace}
                                onClose={() => {
                                    setPanel('inspector');
                                    exitTrace();
                                }}
                            />
                        ) : (
                            selectedNode && (
                                <Inspector
                                    key={selectedNode.id}
                                    node={selectedNode}
                                    catalog={catalog}
                                    options={options}
                                    issues={liveIssues.filter((issue) => issue.node_id === selectedNode.id)}
                                    variables={variables}
                                    triggerType={(trigger?.type as TriggerType) ?? null}
                                    readOnly={!canEdit}
                                    onChange={(config, key) => updateConfig(selectedNode.id, config, key)}
                                    onChangeType={(type) => changeTriggerType(selectedNode.id, type)}
                                    onDuplicate={duplicateSelection}
                                    onDelete={() => removeElements([selectedNode.id], [])}
                                    onClose={() => select([])}
                                />
                            )
                        )}
                    </div>
                )}
            </div>
        </>
    );
}

function CanvasToolbar({
    canEdit,
    history,
    showMinimap,
    onToggleMinimap,
    onTidy,
    hasNodes,
}: {
    canEdit: boolean;
    history: { canUndo: boolean; canRedo: boolean; undo: () => void; redo: () => void };
    showMinimap: boolean;
    onToggleMinimap: () => void;
    onTidy: () => void;
    hasNodes: boolean;
}) {
    const flow = useReactFlow();
    const { zoom } = useViewport();
    const mod = isMac ? '⌘' : 'Ctrl+';

    return (
        <Panel position="bottom-left" className="!m-3 flex items-center gap-1">
            <div className="flex items-center rounded-lg border bg-card p-0.5 shadow-sm">
                <ToolButton
                    label={t('automations.canvas.zoomOut')}
                    onClick={() => void flow.zoomOut({ duration: 200 })}
                >
                    <Minus />
                </ToolButton>
                <WithTooltip label={t('automations.canvas.resetZoom')}>
                    <button
                        type="button"
                        onClick={() => void flow.zoomTo(1, { duration: 200 })}
                        className="h-7 w-12 rounded-md font-mono text-[11px] text-muted-foreground tabular-nums outline-none hover:bg-accent hover:text-foreground focus-visible:ring-[3px] focus-visible:ring-ring/50"
                    >
                        {Math.round(zoom * 100)}%
                    </button>
                </WithTooltip>
                <ToolButton label={t('automations.canvas.zoomIn')} onClick={() => void flow.zoomIn({ duration: 200 })}>
                    <Plus />
                </ToolButton>
                <ToolButton
                    label={t('automations.canvas.fit')}
                    onClick={() => void flow.fitView({ padding: '10%', maxZoom: 1, duration: 300 })}
                >
                    <Maximize />
                </ToolButton>
            </div>
            <div className="flex items-center rounded-lg border bg-card p-0.5 shadow-sm">
                {canEdit && (
                    <>
                        <ToolButton
                            label={`${t('automations.canvas.undo')} (${mod}Z)`}
                            onClick={history.undo}
                            disabled={!history.canUndo}
                        >
                            <Undo2 />
                        </ToolButton>
                        <ToolButton
                            label={`${t('automations.canvas.redo')} (${mod}⇧Z)`}
                            onClick={history.redo}
                            disabled={!history.canRedo}
                        >
                            <Redo2 />
                        </ToolButton>
                        <ToolButton label={t('automations.canvas.tidy')} onClick={onTidy} disabled={!hasNodes}>
                            <Wand2 />
                        </ToolButton>
                    </>
                )}
                <ToolButton label={t('automations.canvas.minimap')} onClick={onToggleMinimap} pressed={showMinimap}>
                    <MapIcon />
                </ToolButton>
            </div>
            {canEdit && (
                <span className="ml-1 rounded-md bg-background/80 px-1.5 py-1 text-[11px] text-subtle backdrop-blur max-xl:hidden">
                    {t('automations.canvas.shortcutHint', { key: `${mod}K` })}
                </span>
            )}
        </Panel>
    );
}

function ToolButton({
    label,
    onClick,
    disabled,
    pressed,
    children,
}: {
    label: string;
    onClick: () => void;
    disabled?: boolean;
    pressed?: boolean;
    children: ReactNode;
}) {
    return (
        <WithTooltip label={label}>
            <button
                type="button"
                aria-label={label}
                aria-pressed={pressed}
                onClick={onClick}
                disabled={disabled}
                className={cn(
                    'flex size-7 items-center justify-center rounded-md text-muted-foreground outline-none hover:bg-accent hover:text-foreground focus-visible:ring-[3px] focus-visible:ring-ring/50 disabled:pointer-events-none disabled:opacity-40 [&_svg]:size-3.5',
                    pressed && 'bg-brand-soft text-brand hover:bg-brand-soft hover:text-brand',
                )}
            >
                {children}
            </button>
        </WithTooltip>
    );
}

function TriggerChooser({ catalog, onPick }: { catalog: EditProps['catalog']; onPick: (type: NodeType) => void }) {
    const triggers = catalog.filter((definition) => definition.category === 'trigger');

    return (
        <div className="pointer-events-none absolute inset-0 z-10 flex items-center justify-center p-6">
            <section className="pointer-events-auto w-full max-w-md rounded-2xl border bg-card p-6 shadow-lg animate-in duration-300 fade-in zoom-in-95">
                <span className="flex size-10 items-center justify-center rounded-full bg-brand-soft text-brand">
                    <Workflow className="size-5" />
                </span>
                <h2 className="mt-4 text-lg font-semibold">{t('automations.empty.title')}</h2>
                <p className="mt-1 text-sm text-muted-foreground">{t('automations.empty.description')}</p>
                <ul className="mt-5 grid gap-2">
                    {triggers.map((definition) => {
                        const Icon = nodeIcons[definition.type];

                        return (
                            <li key={definition.type}>
                                <button
                                    type="button"
                                    onClick={() => onPick(definition.type)}
                                    className="flex w-full items-center gap-3 rounded-xl border px-3 py-2.5 text-left transition-colors outline-none hover:border-brand hover:bg-brand-soft focus-visible:ring-[3px] focus-visible:ring-ring/50"
                                >
                                    <span
                                        className={cn(
                                            'flex size-8 shrink-0 items-center justify-center rounded-lg',
                                            categoryStyles.trigger.tile,
                                        )}
                                    >
                                        <Icon className="size-4" />
                                    </span>
                                    <span className="grid gap-0.5">
                                        <span className="text-sm font-medium">{nodeTitle(definition.type)}</span>
                                        <span className="text-xs text-muted-foreground">
                                            {nodeDescription(definition.type)}
                                        </span>
                                    </span>
                                </button>
                            </li>
                        );
                    })}
                </ul>
                <p className="mt-4 flex items-center gap-1.5 text-xs text-subtle">
                    <LayoutList className="size-3.5" /> {t('automations.empty.hint')}
                </p>
            </section>
        </div>
    );
}
