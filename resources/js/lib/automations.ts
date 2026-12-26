import { t, type MessageKey } from '@/lib/i18n';
import type {
    ConditionRule,
    EditorOptions,
    EventSample,
    Graph,
    GraphEdge,
    GraphNode,
    HoldReason,
    NodeCategory,
    NodeConfigs,
    NodeDefinition,
    NodeType,
    RunStep,
    RunTrace,
    Scope,
    Targets,
    TriggerType,
    VariableDefinition,
} from '@/types/automations';

type PluralPrefix<K> = K extends `${infer P}.one` ? P : never;

/** Picks the `one` or `other` wording under `key`. */
export function plural(key: PluralPrefix<MessageKey>, count: number): string {
    return t(`${key}.${count === 1 ? 'one' : 'other'}` as MessageKey, { count });
}

const locale = () => (typeof document === 'undefined' ? 'en' : document.documentElement.lang || 'en');

// ---------------------------------------------------------------------------------------------
// Ids
// ---------------------------------------------------------------------------------------------

function randomId(prefix: string, taken: Set<string>): string {
    for (;;) {
        const id = `${prefix}${Math.random().toString(36).slice(2, 8)}`;

        if (!taken.has(id)) {
            return id;
        }
    }
}

/** A node id is the durable name of its step, so it is made once and never changes. */
export function newNodeId(graph: Graph): string {
    return randomId('n_', new Set(graph.nodes.map((node) => node.id)));
}

export function newEdgeId(graph: Graph): string {
    return randomId('e_', new Set(graph.edges.map((edge) => edge.id)));
}

// ---------------------------------------------------------------------------------------------
// The catalog
// ---------------------------------------------------------------------------------------------

export const categoryOrder: NodeCategory[] = ['trigger', 'logic', 'action'];

export function categoryOf(type: NodeType): NodeCategory {
    return type.split('.')[0] as NodeCategory;
}

export function definitionOf(catalog: NodeDefinition[], type: NodeType): NodeDefinition | undefined {
    return catalog.find((definition) => definition.type === type);
}

/** Whether a trigger is about services instead of monitors. */
export function isAboutService(type: NodeType | null | undefined): boolean {
    return type?.startsWith('trigger.service_') ?? false;
}

/** The scopes a trigger can have; services have no tags or environment of their own. */
export function scopeKinds(isAboutServices: boolean): Scope['kind'][] {
    return isAboutServices ? ['all', 'service', 'group'] : ['all', 'monitor', 'group', 'tag', 'environment', 'service'];
}

export function nodeTitle(type: NodeType): string {
    return t(`automations.nodes.${type}.title` as MessageKey);
}

export function nodeDescription(type: NodeType): string {
    return t(`automations.nodes.${type}.description` as MessageKey);
}

export function handleLabel(handle: string): string {
    return t(`automations.handles.${handle}` as MessageKey);
}

/** Whether a node of `definition` may come right after a node of `category`. Triggers only ever start a flow. */
export function canFollow(definition: NodeDefinition, category: NodeCategory): boolean {
    return (
        definition.category !== 'trigger' &&
        (definition.allowed_after.length === 0 || definition.allowed_after.includes(category))
    );
}

export function createNode<T extends NodeType>(
    graph: Graph,
    definition: NodeDefinition,
    position: { x: number; y: number },
): GraphNode<T> {
    return {
        id: newNodeId(graph),
        type: definition.type as T,
        version: definition.version,
        config: structuredClone(definition.default_config) as NodeConfigs[T],
        position,
    };
}

// ---------------------------------------------------------------------------------------------
// Graph questions
// ---------------------------------------------------------------------------------------------

export function triggerOf(graph: Graph): GraphNode | undefined {
    return graph.nodes.find((node) => categoryOf(node.type) === 'trigger');
}

/** Whether `to` can be reached from `from` by following edges, which a new edge back would turn into a loop. */
export function reaches(graph: Graph, from: string, to: string): boolean {
    const seen = new Set<string>();
    const stack = [from];

    while (stack.length > 0) {
        const id = stack.pop()!;

        if (id === to) {
            return true;
        }

        if (seen.has(id)) {
            continue;
        }

        seen.add(id);
        stack.push(...graph.edges.filter((edge) => edge.source === id).map((edge) => edge.target));
    }

    return false;
}

export function canConnect(
    graph: Graph,
    catalog: NodeDefinition[],
    source: string,
    handle: string,
    target: string,
): boolean {
    const from = graph.nodes.find((node) => node.id === source);
    const to = graph.nodes.find((node) => node.id === target);
    const definition = to && definitionOf(catalog, to.type);

    if (!from || !definition || source === target) {
        return false;
    }

    return (
        canFollow(definition, categoryOf(from.type)) &&
        !graph.edges.some(
            (edge) => edge.source === source && edge.source_handle === handle && edge.target === target,
        ) &&
        !reaches(graph, target, source)
    );
}

/** The handles of a node that lead nowhere yet. */
export function openHandles(graph: Graph, catalog: NodeDefinition[], node: GraphNode): string[] {
    const handles = definitionOf(catalog, node.type)?.handles ?? [];

    return handles
        .map((handle) => handle.id)
        .filter((id) => !graph.edges.some((edge) => edge.source === node.id && edge.source_handle === id));
}

/** The variables a message may use: the trigger's. */
export function variablesFor(graph: Graph, catalog: NodeDefinition[]): VariableDefinition[] {
    const trigger = triggerOf(graph);

    return trigger ? (definitionOf(catalog, trigger.type)?.variables ?? []) : [];
}

/** The same graph whatever order the keys arrived in. */
export function sameGraph(a: Graph | null | undefined, b: Graph | null | undefined): boolean {
    return canonical(a) === canonical(b);
}

function canonical(value: unknown): string {
    return JSON.stringify(value, (_key, entry: unknown) =>
        entry && typeof entry === 'object' && !Array.isArray(entry)
            ? Object.fromEntries(Object.entries(entry).sort(([a], [b]) => a.localeCompare(b)))
            : entry,
    );
}

/** Every node a run reaches by following edges from the trigger, in the order a reader meets them. */
export function walk(graph: Graph): GraphNode[] {
    const trigger = triggerOf(graph);
    const order: GraphNode[] = [];
    const seen = new Set<string>();
    const visit = (node: GraphNode | undefined) => {
        if (!node || seen.has(node.id)) {
            return;
        }

        seen.add(node.id);
        order.push(node);
        graph.edges
            .filter((edge) => edge.source === node.id)
            .forEach((edge) => visit(graph.nodes.find((candidate) => candidate.id === edge.target)));
    };

    visit(trigger);

    return order;
}

// ---------------------------------------------------------------------------------------------
// Durations
// ---------------------------------------------------------------------------------------------

const units: Record<string, number> = { s: 1, m: 60, h: 3600, d: 86400, w: 604800 };

/** Reads "15m", "1h 30m", "90s", "2 days" or a bare number of minutes. Null when it isn't a length of time. */
export function parseDuration(text: string): number | null {
    const input = text.trim().toLowerCase();

    if (input === '') {
        return null;
    }

    if (/^\d+(\.\d+)?$/.test(input)) {
        return Math.round(Number(input) * 60);
    }

    const pattern = /(\d+(?:\.\d+)?)\s*(s|sec|secs|seconds?|m|min|mins|minutes?|h|hr|hrs|hours?|d|days?|w|weeks?)\b/g;
    let total = 0;
    let consumed = '';

    for (const match of input.matchAll(pattern)) {
        total += Number(match[1]) * units[match[2][0]];
        consumed += match[0];
    }

    // Anything left over that is not a separator means the text holds something we could not read.
    const leftover = input.replace(pattern, '').replace(/[\s,]|and/g, '');

    return consumed && !leftover ? Math.round(total) : null;
}

/** The short form people type: 1h 30m. */
export function shortDuration(seconds: number): string {
    if (seconds <= 0) {
        return '0m';
    }

    const parts: string[] = [];
    let rest = seconds;

    for (const [unit, size] of [
        ['d', 86400],
        ['h', 3600],
        ['m', 60],
        ['s', 1],
    ] as const) {
        if (rest >= size) {
            parts.push(`${Math.floor(rest / size)}${unit}`);
            rest %= size;
        }
    }

    return parts.join(' ');
}

/** The long form for reading: 1 hour and 30 minutes. */
export function longDuration(seconds: number): string {
    if (seconds <= 0) {
        return t('automations.duration.none');
    }

    const parts: string[] = [];
    let rest = seconds;

    for (const [unit, size] of [
        ['day', 86400],
        ['hour', 3600],
        ['minute', 60],
        ['second', 1],
    ] as const) {
        if (rest >= size) {
            parts.push(
                new Intl.NumberFormat(locale(), { style: 'unit', unit, unitDisplay: 'long' }).format(
                    Math.floor(rest / size),
                ),
            );
            rest %= size;
        }
    }

    return new Intl.ListFormat(locale(), { type: 'conjunction' }).format(parts);
}

// ---------------------------------------------------------------------------------------------
// Words for what a node does
// ---------------------------------------------------------------------------------------------

function listNames(names: string[], max = 2): string {
    if (names.length <= max) {
        return new Intl.ListFormat(locale(), { type: 'conjunction', style: 'short' }).format(names);
    }

    return t('automations.summary.andMore', { names: names.slice(0, max).join(', '), count: names.length - max });
}

function scopeOptions(scope: Scope, options: EditorOptions): { id: string; name: string }[] {
    switch (scope.kind) {
        case 'monitor':
            return options.monitors;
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

export function scopeNames(scope: Scope, options: EditorOptions): string[] {
    if (scope.kind === 'all') {
        return [];
    }

    const known = scopeOptions(scope, options);

    return scope.ids.map((id) => known.find((option) => option.id === id)?.name ?? t('automations.summary.removed'));
}

/** "All monitors", "Tag: production", "Shop API and Blog". */
export function describeScope(scope: Scope, names: string[], isAboutServices = false): string {
    if (scope.kind === 'all') {
        return t(isAboutServices ? 'automations.scope.summary.allServices' : 'automations.scope.summary.all');
    }

    if (names.length === 0) {
        return t(isAboutServices ? 'automations.scope.summary.noServices' : 'automations.scope.summary.none');
    }

    const list = listNames(names);

    return scope.kind === 'monitor' ? list : t(`automations.scope.summary.${scope.kind}`, { names: list });
}

export function describeTargets(targets: Targets, options: EditorOptions): string {
    if (targets.kind === 'monitor_channels') {
        return t('automations.targets.monitorChannels');
    }

    if (targets.channel_ids.length === 0) {
        return t('automations.targets.none');
    }

    return listNames(
        targets.channel_ids.map(
            (id) => options.channels.find((channel) => channel.id === id)?.name ?? t('automations.summary.removed'),
        ),
    );
}

export function describeRule(rule: ConditionRule, options: EditorOptions): string {
    const field = t(`automations.condition.fields.${rule.field}`);
    const operator = t(`automations.condition.operators.${rule.operator}`);

    if (typeof rule.value === 'number') {
        return `${field} ${operator} ${longDuration(rule.value)}`;
    }

    const names = rule.value.map((value) => conditionValueName(rule, value, options));

    return `${field} ${operator} ${names.length ? listNames(names) : '…'}`;
}

export function conditionChoices(
    field: ConditionRule['field'],
    options: EditorOptions,
): { id: string; name: string }[] {
    switch (field) {
        case 'monitor':
            return options.monitors;
        case 'group':
            return options.groups;
        case 'tag':
            return options.tags;
        case 'environment':
            return options.environments;
        case 'service':
            return options.services;
        case 'monitor_kind':
            return (['http', 'tcp', 'ping', 'dns', 'certificate', 'domain', 'push'] as const).map((kind) => ({
                id: kind,
                name: t(`monitors.kind.${kind}`),
            }));
        default:
            return [];
    }
}

function conditionValueName(rule: ConditionRule, value: string, options: EditorOptions): string {
    return (
        conditionChoices(rule.field, options).find((choice) => choice.id === value)?.name ??
        t('automations.summary.removed')
    );
}

/** One line for the card on the canvas. */
export function summarizeNode(node: GraphNode, options: EditorOptions): string {
    const config = node.config as NodeConfigs[NodeType];

    switch (node.type) {
        case 'trigger.monitor_down':
        case 'trigger.monitor_up':
        case 'trigger.certificate_expiring':
        case 'trigger.certificate_renewed':
        case 'trigger.service_down':
        case 'trigger.service_up':
        case 'trigger.service_degraded':
        case 'trigger.service_at_risk': {
            const { scope } = config as NodeConfigs[TriggerType];

            return describeScope(scope, scopeNames(scope, options), isAboutService(node.type));
        }
        case 'logic.condition': {
            const { match, rules } = config as NodeConfigs['logic.condition'];

            if (rules.length === 0) {
                return t('automations.summary.noRules');
            }

            return rules.length === 1
                ? describeRule(rules[0], options)
                : t(`automations.summary.rules.${match}`, { count: rules.length });
        }
        case 'logic.delay':
            return t('automations.summary.delay', {
                duration: longDuration((config as NodeConfigs['logic.delay']).seconds),
            });
        case 'logic.wait_for_resolve':
            return t('automations.summary.waitForResolve', {
                duration: longDuration((config as NodeConfigs['logic.wait_for_resolve']).timeout_seconds),
            });
        case 'action.notify':
            return describeTargets((config as NodeConfigs['action.notify']).targets, options);
        case 'action.notify_alerted':
            return t('automations.summary.notifyAlerted');
        case 'action.notify_subscribers':
            return t('automations.summary.notifySubscribers');
        case 'action.remind': {
            const remind = config as RemindConfig;
            const every =
                remind.interval_seconds === null
                    ? t('automations.summary.monitorInterval')
                    : t('automations.summary.every', { duration: shortDuration(remind.interval_seconds) });

            return t(remind.max_times === null ? 'automations.summary.remindForever' : 'automations.summary.remind', {
                targets: describeTargets(remind.targets, options),
                every,
                count: remind.max_times ?? 0,
            });
        }
    }
}

/** A remind node; a null interval follows each monitor's own reminder setting. */
export type RemindConfig = Omit<NodeConfigs['action.remind'], 'interval_seconds'> & { interval_seconds: number | null };

export function hasCustomMessage(node: GraphNode): boolean {
    const config = node.config as { message?: { title: string | null; body: string | null } | null };

    return Boolean(config.message && (config.message.title || config.message.body));
}

// ---------------------------------------------------------------------------------------------
// Message variables
// ---------------------------------------------------------------------------------------------

export type TemplatePart = { text: string } | { variable: string; value: string | null };

/** Splits a message into text and `{{ variable }}` parts, with the value each variable takes in `values`. */
export function templateParts(text: string, values: Record<string, string>): TemplatePart[] {
    const parts: TemplatePart[] = [];
    let last = 0;

    for (const match of text.matchAll(/\{\{\s*([\w.]+)\s*\}\}/g)) {
        if (match.index > last) {
            parts.push({ text: text.slice(last, match.index) });
        }

        parts.push({ variable: match[1], value: values[match[1]] ?? null });
        last = match.index + match[0].length;
    }

    if (last < text.length) {
        parts.push({ text: text.slice(last) });
    }

    return parts;
}

export function sampleValues(variables: VariableDefinition[], sample: EventSample | null): Record<string, string> {
    return Object.fromEntries(
        variables.map((variable) => [variable.path, sample?.variables[variable.path] ?? variable.example]),
    );
}

// ---------------------------------------------------------------------------------------------
// Placing new nodes
// ---------------------------------------------------------------------------------------------

export const nodeWidth = 248;
export const nodeHeight = 84;
const gapX = 88;
const gapY = 40;

type Sizes = Record<string, { width: number; height: number } | undefined>;

function sizeOf(sizes: Sizes, id: string) {
    return sizes[id] ?? { width: nodeWidth, height: nodeHeight };
}

function overlaps(graph: Graph, sizes: Sizes, position: { x: number; y: number }, ignore: string[] = []) {
    return graph.nodes.some((node) => {
        if (ignore.includes(node.id)) {
            return false;
        }

        const size = sizeOf(sizes, node.id);

        return (
            position.x < node.position.x + size.width + 16 &&
            position.x + nodeWidth + 16 > node.position.x &&
            position.y < node.position.y + size.height + 16 &&
            position.y + nodeHeight + 16 > node.position.y
        );
    });
}

/** Right of the source, level with the handle it leaves by, and moved down until nothing is in the way. */
export function positionAfter(graph: Graph, sizes: Sizes, source: GraphNode, handleIndex: number) {
    const size = sizeOf(sizes, source.id);
    const position = {
        x: source.position.x + size.width + gapX,
        y: source.position.y + handleIndex * (nodeHeight + gapY),
    };

    while (overlaps(graph, sizes, position)) {
        position.y += nodeHeight + gapY;
    }

    return position;
}

export function freePosition(graph: Graph, sizes: Sizes, near: { x: number; y: number }) {
    const position = { x: Math.round(near.x - nodeWidth / 2), y: Math.round(near.y - nodeHeight / 2) };

    while (overlaps(graph, sizes, position)) {
        position.y += nodeHeight + gapY;
    }

    return position;
}

/** Makes room for a node between two others: everything downstream of `target` moves right by one column. */
export function shiftDownstream(graph: Graph, target: string, by = nodeWidth + gapX): Graph {
    const moved = new Set<string>();
    const stack = [target];

    while (stack.length > 0) {
        const id = stack.pop()!;

        if (moved.has(id)) {
            continue;
        }

        moved.add(id);
        stack.push(...graph.edges.filter((edge) => edge.source === id).map((edge) => edge.target));
    }

    return {
        ...graph,
        nodes: graph.nodes.map((node) =>
            moved.has(node.id) ? { ...node, position: { x: node.position.x + by, y: node.position.y } } : node,
        ),
    };
}

/** Copies of nodes with fresh ids, and the edges among them. */
export function cloneNodes(
    graph: Graph,
    nodes: GraphNode[],
    edges: GraphEdge[],
    offset: { x: number; y: number },
): { nodes: GraphNode[]; edges: GraphEdge[] } {
    const ids = new Map<string, string>();
    const working: Graph = { ...graph, nodes: [...graph.nodes], edges: [...graph.edges] };
    const copies = nodes.map((node) => {
        const copy: GraphNode = {
            ...structuredClone(node),
            id: newNodeId(working),
            position: { x: node.position.x + offset.x, y: node.position.y + offset.y },
        };

        ids.set(node.id, copy.id);
        working.nodes.push(copy);

        return copy;
    });
    const copiedEdges = edges
        .filter((edge) => ids.has(edge.source) && ids.has(edge.target))
        .map((edge) => {
            const copy = {
                ...edge,
                id: newEdgeId(working),
                source: ids.get(edge.source)!,
                target: ids.get(edge.target)!,
            };

            working.edges.push(copy);

            return copy;
        });

    return { nodes: copies, edges: copiedEdges };
}

// ---------------------------------------------------------------------------------------------
// Run traces
// ---------------------------------------------------------------------------------------------

export interface TraceView {
    steps: Map<string, RunStep>;
    takenEdges: Set<string>;
}

/** Which steps ran and which edges the run followed out of them. */
export function traceView(graph: Graph, trace: RunTrace): TraceView {
    const steps = new Map(trace.steps.map((step) => [step.node_id, step]));
    const takenEdges = new Set(
        graph.edges
            .filter((edge) => steps.get(edge.source)?.handle === edge.source_handle && steps.has(edge.target))
            .map((edge) => edge.id),
    );

    return { steps, takenEdges };
}

/** A step's output in a few words: "Sent to Ops Slack and Email", "Outcome: timeout". */
const heldKeys = new Set(['held', 'held_by', 'suppressed']);
const isEmptyList = (value: unknown) => Array.isArray(value) && value.length === 0;

export function describeOutput(output: Record<string, unknown> | null): string[] {
    if (!output) {
        return [];
    }

    return (
        Object.entries(output)
            // "Sent to nobody" says nothing a held line beside it doesn't say better.
            .filter(([key, value]) => !heldKeys.has(key) && !(isEmptyList(value) && heldText(output)))
            .filter(([, value]) => value !== null)
            // A test never waits, so "Waited 0" would only be noise.
            .filter(([key, value]) => !(key === 'waited' && value === 0))
            .map(([key, value]) => {
                const text = Array.isArray(value)
                    ? value.length === 0
                        ? t('automations.output.nobody')
                        : listNames(value.map(String), 3)
                    : key === 'waited' && typeof value === 'number'
                      ? longDuration(value)
                      : key === 'outcome'
                        ? handleLabel(String(value))
                        : String(value);
                const label = t(`automations.output.${key}` as MessageKey);

                return label === `automations.output.${key}`
                    ? `${key.replaceAll('_', ' ')}: ${text}`
                    : `${label} ${text}`;
            })
    );
}

const holdReasons: HoldReason[] = ['channel_limit', 'flow_limit', 'global_limit'];

export function holdReasonText(reason: HoldReason): string {
    return t(`automations.held.reasons.${reason}`);
}

/** Alerts a limit kept back, such as "Held back: Ops mail (channel limit)"; null when nothing was held. */
export function heldText(output: Record<string, unknown> | null): string | null {
    const names = output?.held ?? output?.suppressed;

    if (!Array.isArray(names) || names.length === 0) {
        return null;
    }

    const reason = holdReasons.find((candidate) => candidate === output?.held_by);
    const list = listNames(names.map(String), 3);

    return reason
        ? t('automations.held.withReason', { names: list, reason: holdReasonText(reason) })
        : t('automations.held.plain', { names: list });
}

/** Why a run ended early, such as `resolved`. */
export function reasonText(reason: string): string {
    const key = `automations.runs.reasons.${reason}` as MessageKey;
    const text = t(key);

    return text === key ? reason.replaceAll('_', ' ') : text;
}
