import { WithTooltip } from '@/components/ui/tooltip';
import { SelectInput } from '@/components/select-input';
import { ChevronDown, Copy, Plus, Trash2, TriangleAlert, X } from 'lucide-react';
import type { ReactNode } from 'react';

import { issueText } from '@/components/automations/flow-canvas';
import { MessageEditor } from '@/components/automations/message-editor';
import { categoryStyles, nodeIcons } from '@/components/automations/node-meta';
import { ChoiceList, DurationInput, ScopePicker, TargetsPicker } from '@/components/automations/pickers';
import { Segmented } from '@/components/segmented';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover';
import {
    categoryOf,
    conditionChoices,
    isAboutService,
    nodeDescription,
    nodeTitle,
    type RemindConfig,
} from '@/lib/automations';
import { t } from '@/lib/i18n';
import { cn } from '@/lib/utils';
import type {
    ConditionField,
    ConditionRule,
    EditorOptions,
    GraphIssue,
    GraphNode,
    MessageOverride,
    NodeConfigs,
    NodeDefinition,
    NodeType,
    TriggerType,
    VariableDefinition,
} from '@/types/automations';

interface Props {
    node: GraphNode;
    catalog: NodeDefinition[];
    options: EditorOptions;
    issues: GraphIssue[];
    variables: VariableDefinition[];
    /** The flow's trigger, whose recent events fill the message preview. */
    triggerType: TriggerType | null;
    readOnly?: boolean;
    /** `key` groups quick edits of one field into a single undo step. */
    onChange: (config: NodeConfigs[NodeType], key: string) => void;
    onChangeType: (type: NodeType) => void;
    onDuplicate: () => void;
    onDelete: () => void;
    onClose: () => void;
}

export function Inspector({
    node,
    catalog,
    options,
    issues,
    variables,
    triggerType,
    readOnly = false,
    onChange,
    onChangeType,
    onDuplicate,
    onDelete,
    onClose,
}: Props) {
    const category = categoryOf(node.type);
    const Icon = nodeIcons[node.type];
    const triggers = catalog.filter((definition) => definition.category === 'trigger');
    const samples = options.samples.filter((sample) => sample.type === triggerType);

    return (
        <aside aria-label={t('automations.inspector.label')} className="flex h-full min-h-0 flex-col">
            <header className="flex items-start gap-3 border-b p-4">
                <span
                    className={cn(
                        'flex size-9 shrink-0 items-center justify-center rounded-lg',
                        categoryStyles[category].tile,
                    )}
                >
                    <Icon className="size-4.5" />
                </span>
                <div className="min-w-0 flex-1">
                    {category === 'trigger' && !readOnly ? (
                        <SelectInput
                            size="bare"
                            value={node.type}
                            onChange={onChangeType}
                            aria-label={t('automations.inspector.triggerType')}
                            className="-ml-1 max-w-full text-base font-semibold"
                            options={triggers.map((definition) => ({
                                value: definition.type,
                                label: nodeTitle(definition.type),
                            }))}
                        />
                    ) : (
                        <h2 className="text-base font-semibold">{nodeTitle(node.type)}</h2>
                    )}
                    <p className="mt-0.5 text-sm text-muted-foreground">{nodeDescription(node.type)}</p>
                </div>
                <Button variant="ghost" size="icon-sm" onClick={onClose} aria-label={t('automations.inspector.close')}>
                    <X />
                </Button>
            </header>

            <div className="min-h-0 flex-1 overflow-y-auto">
                {issues.length > 0 && (
                    <ul className="grid gap-1.5 border-b bg-destructive/5 px-4 py-3">
                        {issues.map((issue, index) => (
                            <li key={index} className="flex items-start gap-2 text-sm text-destructive">
                                <TriangleAlert className="mt-0.5 size-3.5 shrink-0" />
                                {issueText(issue)}
                            </li>
                        ))}
                    </ul>
                )}

                <fieldset disabled={readOnly} className="grid gap-6 p-4">
                    <NodeForm
                        node={node}
                        options={options}
                        variables={variables}
                        samples={samples}
                        triggerType={triggerType}
                        onChange={onChange}
                    />
                </fieldset>
            </div>

            {!readOnly && (
                <footer className="flex items-center gap-2 border-t px-4 py-3">
                    <WithTooltip label={t('automations.inspector.stepId')}>
                        <span className="mr-auto font-mono text-[11px] text-subtle">{node.id}</span>
                    </WithTooltip>
                    {category !== 'trigger' && (
                        <Button variant="outline" size="sm" onClick={onDuplicate}>
                            <Copy /> {t('automations.inspector.duplicate')}
                        </Button>
                    )}
                    <Button
                        variant="outline"
                        size="sm"
                        onClick={onDelete}
                        className="text-destructive hover:text-destructive"
                    >
                        <Trash2 /> {t('automations.inspector.delete')}
                    </Button>
                </footer>
            )}
        </aside>
    );
}

function Section({
    label,
    htmlFor,
    hint,
    children,
}: {
    label: string;
    htmlFor?: string;
    hint?: string;
    children: ReactNode;
}) {
    return (
        <section className="grid gap-2">
            {htmlFor ? (
                <Label htmlFor={htmlFor}>{label}</Label>
            ) : (
                <h3 className="text-sm leading-none font-medium">{label}</h3>
            )}
            {hint && <p className="-mt-0.5 text-xs text-muted-foreground">{hint}</p>}
            {children}
        </section>
    );
}

function NodeForm({
    node,
    options,
    variables,
    samples,
    triggerType,
    onChange,
}: {
    node: GraphNode;
    options: EditorOptions;
    variables: VariableDefinition[];
    samples: EditorOptions['samples'];
    triggerType: TriggerType | null;
    onChange: (config: NodeConfigs[NodeType], key: string) => void;
}) {
    const message = (config: { message: MessageOverride | null }) => (
        <Section label={t('automations.inspector.message')}>
            <MessageEditor
                message={config.message}
                variables={variables}
                samples={samples}
                onChange={(next) => onChange({ ...config, message: next } as NodeConfigs[NodeType], 'message')}
            />
        </Section>
    );

    switch (node.type) {
        case 'trigger.monitor_down':
        case 'trigger.monitor_up':
        case 'trigger.certificate_expiring':
        case 'trigger.certificate_renewed':
        case 'trigger.service_down':
        case 'trigger.service_up':
        case 'trigger.service_degraded':
        case 'trigger.service_at_risk': {
            const config = node.config as NodeConfigs[TriggerType];
            const isAboutServices = isAboutService(node.type);

            return (
                <Section
                    label={t(isAboutServices ? 'automations.inspector.services' : 'automations.inspector.scope')}
                    hint={t(isAboutServices ? 'automations.inspector.servicesHint' : 'automations.inspector.scopeHint')}
                >
                    <ScopePicker
                        scope={config.scope}
                        options={options}
                        isAboutServices={isAboutServices}
                        onChange={(scope) => onChange({ scope }, 'scope')}
                    />
                </Section>
            );
        }
        case 'logic.condition':
            return (
                <ConditionBuilder
                    config={node.config as NodeConfigs['logic.condition']}
                    options={options}
                    isAboutServices={isAboutService(triggerType)}
                    onChange={(config, key) => onChange(config, key)}
                />
            );
        case 'logic.delay': {
            const config = node.config as NodeConfigs['logic.delay'];

            return (
                <Section
                    label={t('automations.inspector.delay')}
                    htmlFor="delay"
                    hint={t('automations.inspector.delayHint')}
                >
                    <DurationInput
                        id="delay"
                        value={config.seconds}
                        onChange={(seconds) => onChange({ seconds }, 'seconds')}
                    />
                </Section>
            );
        }
        case 'logic.wait_for_resolve': {
            const config = node.config as NodeConfigs['logic.wait_for_resolve'];

            return (
                <>
                    <Section
                        label={t('automations.inspector.timeout')}
                        htmlFor="timeout"
                        hint={t('automations.inspector.timeoutHint')}
                    >
                        <DurationInput
                            id="timeout"
                            value={config.timeout_seconds}
                            onChange={(timeout_seconds) => onChange({ timeout_seconds }, 'timeout')}
                        />
                    </Section>
                    <Outcomes
                        items={[
                            ['resolved', t('automations.inspector.outcomes.resolved')],
                            ['timeout', t('automations.inspector.outcomes.timeout')],
                        ]}
                    />
                </>
            );
        }
        case 'action.notify': {
            const config = node.config as NodeConfigs['action.notify'];

            return (
                <>
                    <Section label={t('automations.inspector.targets')}>
                        <TargetsPicker
                            targets={config.targets}
                            options={options}
                            onChange={(targets) => onChange({ ...config, targets }, 'targets')}
                        />
                    </Section>
                    {message(config)}
                </>
            );
        }
        case 'action.notify_alerted': {
            const config = node.config as NodeConfigs['action.notify_alerted'];

            return (
                <>
                    <p className="rounded-lg bg-surface-raised px-3 py-2.5 text-sm text-muted-foreground">
                        {t('automations.inspector.notifyAlertedHint')}
                    </p>
                    {message(config)}
                </>
            );
        }
        case 'action.notify_subscribers':
            return (
                <p className="rounded-lg bg-surface-raised px-3 py-2.5 text-sm text-muted-foreground">
                    {t('automations.inspector.notifySubscribersHint')}
                </p>
            );
        case 'action.remind': {
            const config = node.config as RemindConfig;
            const setRemind = (next: RemindConfig, key: string) => onChange(next as NodeConfigs['action.remind'], key);

            return (
                <>
                    <Section label={t('automations.inspector.targets')}>
                        <TargetsPicker
                            targets={config.targets}
                            options={options}
                            onChange={(targets) => setRemind({ ...config, targets }, 'targets')}
                        />
                    </Section>
                    <Section label={t('automations.inspector.interval')}>
                        <Segmented<'monitor' | 'custom'>
                            label={t('automations.inspector.interval')}
                            value={config.interval_seconds === null ? 'monitor' : 'custom'}
                            options={[
                                { value: 'monitor', label: t('automations.inspector.intervalMonitor') },
                                { value: 'custom', label: t('automations.inspector.intervalCustom') },
                            ]}
                            onChange={(choice) =>
                                setRemind(
                                    { ...config, interval_seconds: choice === 'monitor' ? null : 1800 },
                                    'interval',
                                )
                            }
                        />
                        {config.interval_seconds === null ? (
                            <p className="text-xs text-muted-foreground">
                                {t('automations.inspector.intervalMonitorHint')}
                            </p>
                        ) : (
                            <DurationInput
                                id="interval"
                                value={config.interval_seconds}
                                presetValues={[900, 1800, 3600, 14400]}
                                onChange={(interval_seconds) => setRemind({ ...config, interval_seconds }, 'interval')}
                            />
                        )}
                    </Section>
                    <Section label={t('automations.inspector.maxTimes')} htmlFor="max-times">
                        <div className="flex items-center gap-4">
                            <Input
                                id="max-times"
                                type="number"
                                min={1}
                                max={100}
                                disabled={config.max_times === null}
                                value={config.max_times ?? ''}
                                onChange={(event) =>
                                    setRemind(
                                        { ...config, max_times: Math.max(1, Number(event.target.value) || 1) },
                                        'max',
                                    )
                                }
                                className="w-20"
                            />
                            <label className="flex items-center gap-2 text-sm">
                                <Checkbox
                                    checked={config.max_times === null}
                                    onCheckedChange={(checked) =>
                                        setRemind({ ...config, max_times: checked === true ? null : 3 }, 'max')
                                    }
                                />
                                {t('automations.inspector.noLimit')}
                            </label>
                        </div>
                        <p className="text-xs text-muted-foreground">{t('automations.inspector.remindHint')}</p>
                    </Section>
                    {message(config as NodeConfigs['action.remind'])}
                </>
            );
        }
    }
}

function Outcomes({ items }: { items: [string, string][] }) {
    return (
        <section className="grid gap-2">
            <h3 className="text-sm leading-none font-medium">{t('automations.inspector.outcomes.label')}</h3>
            <dl className="grid gap-2 text-sm">
                {items.map(([handle, text]) => (
                    <div key={handle} className="flex items-start gap-2">
                        <dt className="shrink-0 rounded-full border px-2 font-mono text-[11px] leading-5">
                            {t(`automations.handles.${handle}` as 'automations.handles.next')}
                        </dt>
                        <dd className="text-muted-foreground">{text}</dd>
                    </div>
                ))}
            </dl>
        </section>
    );
}

// ---------------------------------------------------------------------------------------------
// Conditions
// ---------------------------------------------------------------------------------------------

const fields: ConditionField[] = [
    'monitor',
    'group',
    'tag',
    'environment',
    'service',
    'monitor_kind',
    'down_for_seconds',
];
const serviceFields: ConditionField[] = ['service', 'group', 'down_for_seconds'];

function defaultRule(field: ConditionField): ConditionRule {
    return field === 'down_for_seconds' ? { field, operator: 'gte', value: 300 } : { field, operator: 'in', value: [] };
}

const selectClass =
    'h-8 min-w-0 rounded-md border border-input bg-transparent px-2 text-sm shadow-xs outline-none focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 dark:bg-input/30';

export function ConditionBuilder({
    config,
    options,
    isAboutServices,
    onChange,
}: {
    config: NodeConfigs['logic.condition'];
    options: EditorOptions;
    isAboutServices: boolean;
    onChange: (config: NodeConfigs['logic.condition'], key: string) => void;
}) {
    function update(index: number, rule: ConditionRule) {
        onChange(
            { ...config, rules: config.rules.map((existing, at) => (at === index ? rule : existing)) },
            `rule-${index}`,
        );
    }

    return (
        <>
            <Section label={t('automations.condition.label')}>
                {config.rules.length > 1 && (
                    <div className="flex items-center gap-2 text-sm text-muted-foreground">
                        <Segmented<'all' | 'any'>
                            label={t('automations.condition.match')}
                            value={config.match}
                            options={[
                                { value: 'all', label: t('automations.condition.all') },
                                { value: 'any', label: t('automations.condition.any') },
                            ]}
                            onChange={(match) => onChange({ ...config, match }, 'match')}
                        />
                        {t('automations.condition.ofThese')}
                    </div>
                )}

                <ol className="grid gap-2">
                    {config.rules.map((rule, index) => (
                        <li key={index} className="grid gap-2 rounded-lg border bg-background p-2.5">
                            <div className="flex items-center gap-1.5">
                                {index > 0 && (
                                    <span className="font-mono text-[10px] text-subtle uppercase">
                                        {t(`automations.condition.joiner.${config.match}`)}
                                    </span>
                                )}
                                <SelectInput
                                    size="sm"
                                    value={rule.field}
                                    onChange={(field) => update(index, defaultRule(field))}
                                    aria-label={t('automations.condition.field')}
                                    className="flex-1"
                                    options={(isAboutServices ? serviceFields : fields).map((field) => ({
                                        value: field,
                                        label: t(`automations.condition.fields.${field}`),
                                    }))}
                                />
                                <SelectInput
                                    size="sm"
                                    value={rule.operator}
                                    onChange={(operator) => update(index, { ...rule, operator })}
                                    aria-label={t('automations.condition.operator')}
                                    className="w-28"
                                    options={(rule.field === 'down_for_seconds'
                                        ? (['gte', 'lte'] as const)
                                        : (['in', 'not_in'] as const)
                                    ).map((operator) => ({
                                        value: operator,
                                        label: t(`automations.condition.operators.${operator}`),
                                    }))}
                                />
                                <Button
                                    variant="ghost"
                                    size="icon-xs"
                                    aria-label={t('automations.condition.remove')}
                                    onClick={() =>
                                        onChange(
                                            { ...config, rules: config.rules.filter((_, at) => at !== index) },
                                            'rules',
                                        )
                                    }
                                >
                                    <X />
                                </Button>
                            </div>
                            {typeof rule.value === 'number' ? (
                                <DurationInput
                                    label={t(`automations.condition.fields.${rule.field}`)}
                                    value={rule.value}
                                    onChange={(value) => update(index, { ...rule, value })}
                                />
                            ) : (
                                <ValuePicker
                                    label={t(`automations.condition.fields.${rule.field}`)}
                                    choices={conditionChoices(rule.field, options)}
                                    selected={rule.value}
                                    onChange={(value) => update(index, { ...rule, value })}
                                />
                            )}
                        </li>
                    ))}
                </ol>

                <Button
                    variant="outline"
                    size="sm"
                    className="w-fit"
                    onClick={() =>
                        onChange(
                            {
                                ...config,
                                rules: [...config.rules, defaultRule(isAboutServices ? 'service' : 'environment')],
                            },
                            'rules',
                        )
                    }
                >
                    <Plus /> {t('automations.condition.add')}
                </Button>
            </Section>

            <Outcomes
                items={[
                    ['true', t('automations.inspector.outcomes.true')],
                    ['false', t('automations.inspector.outcomes.false')],
                ]}
            />
        </>
    );
}

function ValuePicker({
    label,
    choices,
    selected,
    onChange,
}: {
    label: string;
    choices: { id: string; name: string }[];
    selected: string[];
    onChange: (selected: string[]) => void;
}) {
    const names = selected.map((id) => choices.find((choice) => choice.id === id)?.name).filter(Boolean);

    return (
        <Popover>
            <PopoverTrigger asChild>
                <button
                    type="button"
                    className={cn(
                        selectClass,
                        'flex w-full items-center justify-between gap-2 text-left',
                        names.length === 0 && 'text-muted-foreground',
                    )}
                >
                    <span className="truncate">
                        {names.length ? names.join(', ') : t('automations.condition.choose', { label })}
                    </span>
                    <ChevronDown className="size-3.5 shrink-0 opacity-60" />
                </button>
            </PopoverTrigger>
            <PopoverContent align="start" className="w-(--radix-popover-trigger-width) min-w-64 p-2">
                <ChoiceList
                    label={label}
                    choices={choices}
                    selected={selected}
                    onChange={onChange}
                    empty={t('automations.pickers.nothing')}
                />
            </PopoverContent>
        </Popover>
    );
}
