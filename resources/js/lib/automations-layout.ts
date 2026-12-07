import type { Graph, NodeDefinition } from '@/types/automations';

import { definitionOf, nodeHeight, nodeWidth } from '@/lib/automations';

type Sizes = Record<string, { width: number; height: number } | undefined>;

/**
 * Lays the flow out left to right with ELK, keeping each node's outputs in their own order so a
 * "resolved" branch stays above a "timeout" branch. ELK is only loaded the first time someone tidies.
 */
export async function tidyPositions(
    graph: Graph,
    catalog: NodeDefinition[],
    sizes: Sizes,
): Promise<Record<string, { x: number; y: number }>> {
    const { default: ELK } = await import('elkjs/lib/elk.bundled.js');
    const elk = new ELK();

    const layout = await elk.layout({
        id: 'root',
        layoutOptions: {
            'elk.algorithm': 'layered',
            'elk.direction': 'RIGHT',
            'elk.layered.spacing.nodeNodeBetweenLayers': '96',
            'elk.spacing.nodeNode': '40',
            'elk.layered.nodePlacement.strategy': 'BRANDES_KOEPF',
            'elk.layered.considerModelOrder.strategy': 'NODES_AND_EDGES',
            'elk.edgeRouting': 'ORTHOGONAL',
        },
        children: graph.nodes.map((node) => {
            const size = sizes[node.id] ?? { width: nodeWidth, height: nodeHeight };
            const handles = definitionOf(catalog, node.type)?.handles ?? [];

            return {
                id: node.id,
                width: size.width,
                height: size.height,
                layoutOptions: { 'elk.portConstraints': 'FIXED_ORDER' },
                ports: [
                    { id: `${node.id}::in`, layoutOptions: { 'elk.port.side': 'WEST' } },
                    ...handles.map((handle, index) => ({
                        id: `${node.id}::${handle.id}`,
                        layoutOptions: { 'elk.port.side': 'EAST', 'elk.port.index': String(handles.length - index) },
                    })),
                ],
            };
        }),
        edges: graph.edges.map((edge) => ({
            id: edge.id,
            sources: [`${edge.source}::${edge.source_handle}`],
            targets: [`${edge.target}::in`],
        })),
    });

    return Object.fromEntries(
        (layout.children ?? []).map((child) => [
            child.id,
            { x: Math.round(child.x ?? 0), y: Math.round(child.y ?? 0) },
        ]),
    );
}
