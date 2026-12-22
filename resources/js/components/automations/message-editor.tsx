import { WithTooltip } from '@/components/ui/tooltip';
import { SelectInput } from '@/components/select-input';
import { Braces, RotateCcw } from 'lucide-react';
import { useRef, useState, type KeyboardEvent } from 'react';

import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { formatRelative } from '@/lib/format';
import { sampleValues, templateParts } from '@/lib/automations';
import { t } from '@/lib/i18n';
import { cn } from '@/lib/utils';
import type { EventSample, MessageOverride, VariableDefinition } from '@/types/automations';

interface Props {
    message: MessageOverride | null;
    variables: VariableDefinition[];
    samples: EventSample[];
    onChange: (message: MessageOverride | null) => void;
}

/** The standard text, or a custom title and body that may use the trigger's `{{ variables }}`. */
export function MessageEditor({ message, variables, samples, onChange }: Props) {
    const [sampleId, setSampleId] = useState<string>(samples[0]?.id ?? '');

    if (!message) {
        return (
            <div className="flex items-center justify-between gap-3 rounded-lg border border-dashed px-3 py-2.5">
                <p className="text-sm text-muted-foreground">{t('automations.message.standard')}</p>
                <Button variant="outline" size="xs" onClick={() => onChange({ title: null, body: null })}>
                    {t('automations.message.customize')}
                </Button>
            </div>
        );
    }

    const sample = samples.find((candidate) => candidate.id === sampleId) ?? null;
    const values = sampleValues(variables, sample);
    const set = (field: keyof MessageOverride, value: string) =>
        onChange({ ...message, [field]: value === '' ? null : value });

    return (
        <div className="grid gap-3">
            <div className="grid gap-1.5">
                <Label htmlFor="message-title">{t('automations.message.title')}</Label>
                <VariableField
                    id="message-title"
                    value={message.title ?? ''}
                    placeholder={t('automations.message.titlePlaceholder')}
                    variables={variables}
                    onChange={(value) => set('title', value)}
                />
            </div>
            <div className="grid gap-1.5">
                <Label htmlFor="message-body">{t('automations.message.body')}</Label>
                <VariableField
                    id="message-body"
                    multiline
                    value={message.body ?? ''}
                    placeholder={t('automations.message.bodyPlaceholder')}
                    variables={variables}
                    onChange={(value) => set('body', value)}
                />
                <p className="text-xs text-muted-foreground">{t('automations.message.hint')}</p>
            </div>

            <div className="grid gap-2 rounded-lg border bg-background p-3">
                <div className="flex items-center justify-between gap-2">
                    <span className="text-[11px] font-medium tracking-wide text-subtle uppercase">
                        {t('automations.message.preview')}
                    </span>
                    {samples.length > 0 && (
                        <SelectInput
                            size="xs"
                            value={sampleId}
                            onChange={setSampleId}
                            aria-label={t('automations.message.sample')}
                            className="max-w-44"
                            options={[
                                { value: '', label: t('automations.message.examples') },
                                ...samples.map((candidate) => ({
                                    value: candidate.id,
                                    label: `${candidate.monitor?.name ?? candidate.service?.name ?? candidate.type} · ${formatRelative(candidate.occurred_at)}`,
                                })),
                            ]}
                        />
                    )}
                </div>
                <p className="text-sm font-medium">
                    {message.title ? <Rendered text={message.title} values={values} /> : <Standard />}
                </p>
                <p className="text-sm whitespace-pre-wrap text-muted-foreground">
                    {message.body ? <Rendered text={message.body} values={values} /> : <Standard />}
                </p>
            </div>

            <button
                type="button"
                onClick={() => onChange(null)}
                className="inline-flex w-fit items-center gap-1.5 text-xs text-muted-foreground outline-none hover:text-foreground focus-visible:underline"
            >
                <RotateCcw className="size-3" /> {t('automations.message.reset')}
            </button>
        </div>
    );
}

function Standard() {
    return <span className="text-subtle italic">{t('automations.message.standardPart')}</span>;
}

function Rendered({ text, values }: { text: string; values: Record<string, string> }) {
    return templateParts(text, values).map((part, index) =>
        'text' in part ? (
            <span key={index}>{part.text}</span>
        ) : part.value === null ? (
            <span
                key={index}
                title={t('automations.message.unknown', { variable: part.variable })}
                className="rounded-sm bg-destructive/10 px-0.5 font-mono text-[0.9em] text-destructive underline decoration-wavy"
            >
                {`{{ ${part.variable} }}`}
            </span>
        ) : (
            <span key={index} className="rounded-sm bg-brand-soft px-0.5 text-foreground">
                {part.value}
            </span>
        ),
    );
}

/** A text field that offers the trigger's variables after `{{`. */
function VariableField({
    id,
    value,
    placeholder,
    variables,
    multiline = false,
    onChange,
}: {
    id: string;
    value: string;
    placeholder: string;
    variables: VariableDefinition[];
    multiline?: boolean;
    onChange: (value: string) => void;
}) {
    const ref = useRef<HTMLInputElement & HTMLTextAreaElement>(null);
    const [caret, setCaret] = useState<number | null>(null);
    const [active, setActive] = useState(0);
    const [dismissed, setDismissed] = useState(false);

    const before = caret === null ? '' : value.slice(0, caret);
    const typing = /\{\{\s*([\w.]*)$/.exec(before);
    const matches = typing
        ? variables.filter((variable) => variable.path.toLowerCase().includes(typing[1].toLowerCase()))
        : [];
    const isOpen = typing !== null && matches.length > 0 && !dismissed;

    function insert(path: string) {
        const element = ref.current;
        const start = typing ? before.length - typing[0].length : (caret ?? value.length);
        const end = caret ?? value.length;
        const token = `{{ ${path} }}`;
        const next = value.slice(0, start) + token + value.slice(end);

        onChange(next);
        requestAnimationFrame(() => {
            element?.focus();
            element?.setSelectionRange(start + token.length, start + token.length);
            setCaret(start + token.length);
        });
    }

    function onKeyDown(event: KeyboardEvent) {
        if (!isOpen) {
            return;
        }

        if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
            event.preventDefault();
            setActive((current) => (current + (event.key === 'ArrowDown' ? 1 : -1) + matches.length) % matches.length);
        } else if (event.key === 'Enter' || event.key === 'Tab') {
            event.preventDefault();
            insert(matches[Math.min(active, matches.length - 1)].path);
        } else if (event.key === 'Escape') {
            event.preventDefault();
            event.stopPropagation();
            setDismissed(true);
        }
    }

    const shared = {
        id,
        ref,
        value,
        placeholder,
        spellCheck: false,
        autoComplete: 'off',
        role: 'combobox',
        'aria-expanded': isOpen,
        'aria-controls': `${id}-variables`,
        'aria-autocomplete': 'list' as const,
        onChange: (event: { target: { value: string; selectionStart: number | null } }) => {
            onChange(event.target.value);
            setCaret(event.target.selectionStart);
            setActive(0);
            setDismissed(false);
        },
        onSelect: (event: { currentTarget: { selectionStart: number | null } }) =>
            setCaret(event.currentTarget.selectionStart),
        onBlur: () => setTimeout(() => setCaret(null), 150),
        onKeyDown,
    };

    return (
        <div className="relative focus-within:z-30">
            {multiline ? (
                <textarea
                    {...shared}
                    rows={4}
                    className="w-full resize-y rounded-md border border-input bg-transparent py-2 pr-9 pl-3 text-sm shadow-xs outline-none placeholder:text-muted-foreground focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 dark:bg-input/30"
                />
            ) : (
                <Input {...shared} className="pr-9" />
            )}
            <VariableMenu variables={variables} onPick={insert} />
            {isOpen && (
                <ul
                    id={`${id}-variables`}
                    role="listbox"
                    className="absolute top-full right-0 left-0 z-20 mt-1 max-h-52 overflow-y-auto rounded-md border bg-popover p-1 shadow-lg animate-in fade-in-0 zoom-in-95"
                >
                    {matches.map((variable, index) => (
                        <li
                            key={variable.path}
                            role="option"
                            aria-selected={index === active}
                            onMouseDown={(event) => {
                                event.preventDefault();
                                insert(variable.path);
                            }}
                            onMouseEnter={() => setActive(index)}
                            className={cn(
                                'flex cursor-default items-center justify-between gap-3 rounded-sm px-2 py-1.5 text-xs',
                                index === active && 'bg-brand-soft',
                            )}
                        >
                            <span className="font-mono">{variable.path}</span>
                            <span className="truncate text-muted-foreground">{variable.example}</span>
                        </li>
                    ))}
                </ul>
            )}
        </div>
    );
}

/** The `{ }` button in the corner of a field, for people who don't know about `{{`. */
function VariableMenu({ variables, onPick }: { variables: VariableDefinition[]; onPick: (path: string) => void }) {
    const [open, setOpen] = useState(false);

    if (variables.length === 0) {
        return null;
    }

    return (
        <div className="absolute top-1.5 right-1.5">
            <WithTooltip label={t('automations.message.insertVariable')}>
                <button
                    type="button"
                    aria-label={t('automations.message.insertVariable')}
                    aria-expanded={open}
                    onMouseDown={(event) => event.preventDefault()}
                    onClick={() => setOpen((current) => !current)}
                    className="flex size-6 items-center justify-center rounded text-muted-foreground outline-none hover:bg-accent hover:text-foreground focus-visible:ring-[3px] focus-visible:ring-ring/50"
                >
                    <Braces className="size-3.5" />
                </button>
            </WithTooltip>
            {open && (
                <ul className="absolute top-full right-0 z-20 mt-1 w-64 rounded-md border bg-popover p-1 shadow-lg animate-in fade-in-0 zoom-in-95">
                    {variables.map((variable) => (
                        <li key={variable.path}>
                            <button
                                type="button"
                                onMouseDown={(event) => event.preventDefault()}
                                onClick={() => {
                                    setOpen(false);
                                    onPick(variable.path);
                                }}
                                className="flex w-full items-center justify-between gap-3 rounded-sm px-2 py-1.5 text-left text-xs outline-none hover:bg-brand-soft focus-visible:bg-brand-soft"
                            >
                                <span className="font-mono">{variable.path}</span>
                                <span className="truncate text-muted-foreground">{variable.example}</span>
                            </button>
                        </li>
                    ))}
                </ul>
            )}
        </div>
    );
}
