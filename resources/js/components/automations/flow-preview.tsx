import { ReactFlowProvider } from '@xyflow/react';

import { FlowCanvas } from '@/components/automations/flow-canvas';
import type { EditorOptions, Graph, NodeDefinition } from '@/types/automations';

const noOptions: EditorOptions = {
    channels: [],
    monitors: [],
    groups: [],
    tags: [],
    environments: [],
    services: [],
    samples: [],
};

/** A small still picture of a flow, such as on a template card. */
export function FlowPreview({
    graph,
    catalog,
    options = noOptions,
}: {
    graph: Graph;
    catalog: NodeDefinition[];
    options?: EditorOptions;
}) {
    return (
        // A picture only: the card around it names the flow, and its steps would be read out twice.
        <div aria-hidden className="contents" inert>
            <ReactFlowProvider>
                <FlowCanvas graph={graph} catalog={catalog} options={options} compact />
            </ReactFlowProvider>
        </div>
    );
}
