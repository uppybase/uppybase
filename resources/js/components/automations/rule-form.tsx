import { Link, useForm } from '@inertiajs/react';
import { ChevronDown, LoaderCircle, Workflow } from 'lucide-react';
import type { FormEvent, ReactNode } from 'react';

import { DurationInput, ScopePicker, TargetsPicker } from '@/components/automations/pickers';
import { Field } from '@/components/field';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import { Input } from '@/components/ui/input';
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover';
import { Switch } from '@/components/ui/switch';
import { describeScope, describeTargets, longDuration, scopeNames } from '@/lib/automations';
import { keepErrorsInView } from '@/lib/form';
import { t } from '@/lib/i18n';
import { cn } from '@/lib/utils';
import type { EditorOptions, RuleForm as RuleFormData } from '@/types/automations';

interface Props {
    automationId: string | null;
    rule: RuleFormData;
    options: EditorOptions;
}

/** A quick rule, written as the sentence it reads as. It saves as a flow the canvas can open later. */
export function RuleForm({ automationId, rule, options }: Props) {
    const form = useForm<RuleFormData>(rule);
    const { data, errors } = form;
    const errorList = Object.values(errors as Record<string, string | undefined>).filter(
        (error, index, all): error is string => Boolean(error) && all.indexOf(error) === index,
    );

    function submit(event: FormEvent) {
        event.preventDefault();

        if (automationId) {
            form.put(`/automations/${automationId}/rule`, keepErrorsInView);
        } else {
            form.post('/automations/rules', keepErrorsInView);
        }
    }

    return (
        <form onSubmit={submit} className="grid gap-6">
            <Field
                name="name"
                label={t('automations.rule.name')}
                value={data.name}
                error={errors.name}
                placeholder={t('automations.rule.namePlaceholder')}
                onChange={(event) => form.setData('name', event.target.value)}
            />

            <section className="grid gap-4 rounded-xl border bg-card p-5">
                <Sentence>
                    {t('automations.rule.when')}{' '}
                    <Token
                        name={t('automations.rule.tokens.monitors')}
                        label={describeScope(data.scope, scopeNames(data.scope, options))}
                        invalid={Boolean(errors.scope)}
                    >
                        <ScopePicker
                            scope={data.scope}
                            options={options}
                            onChange={(scope) => form.setData('scope', scope)}
                        />
                    </Token>{' '}
                    {t('automations.rule.goesDown')} {t('automations.rule.send')}{' '}
                    <Token
                        name={t('automations.rule.tokens.channels')}
                        label={describeTargets(data.targets, options)}
                        invalid={Boolean(errors.targets)}
                        wide
                    >
                        <TargetsPicker
                            targets={data.targets}
                            options={options}
                            onChange={(targets) => form.setData('targets', targets)}
                        />
                    </Token>{' '}
                    <Token
                        name={t('automations.rule.tokens.delay')}
                        label={
                            data.delay_seconds === 0
                                ? t('automations.rule.rightAway')
                                : t('automations.rule.after', { duration: longDuration(data.delay_seconds) })
                        }
                    >
                        <div className="grid gap-3">
                            <label className="flex items-center gap-2 text-sm">
                                <Checkbox
                                    checked={data.delay_seconds === 0}
                                    onCheckedChange={(checked) =>
                                        form.setData('delay_seconds', checked === true ? 0 : 300)
                                    }
                                />
                                {t('automations.rule.rightAway')}
                            </label>
                            {data.delay_seconds > 0 && (
                                <DurationInput
                                    label={t('automations.rule.tokens.delay')}
                                    value={data.delay_seconds}
                                    onChange={(seconds) => form.setData('delay_seconds', seconds)}
                                    presetValues={[60, 300, 900]}
                                />
                            )}
                            <p className="text-xs text-muted-foreground">{t('automations.rule.delayHint')}</p>
                        </div>
                    </Token>
                    .
                </Sentence>
            </section>

            <section className="grid divide-y rounded-xl border bg-card">
                <Option
                    checked={data.remind_every_seconds !== null}
                    onCheckedChange={(checked) =>
                        form.setData((current) => ({
                            ...current,
                            remind_every_seconds: checked ? 3600 : null,
                            remind_max: checked ? 3 : null,
                        }))
                    }
                    label={t('automations.rule.remindLabel')}
                >
                    {data.remind_every_seconds !== null ? (
                        <Sentence>
                            {t('automations.rule.remindEvery')}{' '}
                            <Token
                                name={t('automations.rule.tokens.remindEvery')}
                                label={longDuration(data.remind_every_seconds)}
                            >
                                <DurationInput
                                    label={t('automations.rule.tokens.remindEvery')}
                                    value={data.remind_every_seconds}
                                    onChange={(seconds) => form.setData('remind_every_seconds', seconds)}
                                    presetValues={[900, 1800, 3600, 14400]}
                                />
                            </Token>{' '}
                            {t('automations.rule.untilRecovers')}{' '}
                            <Token
                                name={t('automations.rule.tokens.remindMax')}
                                label={
                                    data.remind_max === null
                                        ? t('automations.rule.noLimit')
                                        : t('automations.rule.atMost', { count: data.remind_max })
                                }
                            >
                                <div className="flex items-center gap-3">
                                    <Input
                                        type="number"
                                        min={1}
                                        max={100}
                                        aria-label={t('automations.rule.maxTimes')}
                                        disabled={data.remind_max === null}
                                        value={data.remind_max ?? ''}
                                        onChange={(event) =>
                                            form.setData('remind_max', Math.max(1, Number(event.target.value) || 1))
                                        }
                                        className="w-20"
                                    />
                                    <label className="flex items-center gap-2 text-sm">
                                        <Checkbox
                                            checked={data.remind_max === null}
                                            onCheckedChange={(checked) =>
                                                form.setData('remind_max', checked === true ? null : 3)
                                            }
                                        />
                                        {t('automations.rule.noLimit')}
                                    </label>
                                </div>
                            </Token>
                            .
                        </Sentence>
                    ) : (
                        <p className="text-sm text-muted-foreground">{t('automations.rule.remindOff')}</p>
                    )}
                </Option>

                <Option
                    checked={data.escalate !== null}
                    onCheckedChange={(checked) =>
                        form.setData(
                            'escalate',
                            checked ? { after_seconds: 1800, targets: { kind: 'channels', channel_ids: [] } } : null,
                        )
                    }
                    label={t('automations.rule.escalateLabel')}
                >
                    {data.escalate ? (
                        <Sentence>
                            {t('automations.rule.stillDown')}{' '}
                            <Token
                                name={t('automations.rule.tokens.escalateAfter')}
                                label={longDuration(data.escalate.after_seconds)}
                            >
                                <DurationInput
                                    label={t('automations.rule.tokens.escalateAfter')}
                                    value={data.escalate.after_seconds}
                                    onChange={(after_seconds) =>
                                        form.setData('escalate', { ...data.escalate!, after_seconds })
                                    }
                                    presetValues={[900, 1800, 3600]}
                                />
                            </Token>
                            {t('automations.rule.alsoSend')}{' '}
                            <Token
                                name={t('automations.rule.tokens.escalateTo')}
                                label={describeTargets(data.escalate.targets, options)}
                                invalid={Boolean(errors.escalate)}
                                wide
                            >
                                <TargetsPicker
                                    targets={data.escalate.targets}
                                    options={options}
                                    onChange={(targets) => form.setData('escalate', { ...data.escalate!, targets })}
                                />
                            </Token>
                            .
                        </Sentence>
                    ) : (
                        <p className="text-sm text-muted-foreground">{t('automations.rule.escalateOff')}</p>
                    )}
                </Option>

                <Option
                    checked={data.notify_recovery}
                    onCheckedChange={(checked) => form.setData('notify_recovery', checked)}
                    label={t('automations.rule.recoveryLabel')}
                >
                    <p className="text-sm text-muted-foreground">
                        {data.notify_recovery ? t('automations.rule.recoveryOn') : t('automations.rule.recoveryOff')}
                    </p>
                </Option>
            </section>

            {errorList.length > 0 && (
                <ul className="grid gap-1 text-sm text-destructive" aria-live="polite">
                    {errorList.map((error) => (
                        <li key={error}>{error}</li>
                    ))}
                </ul>
            )}

            <div className="flex flex-wrap items-center justify-between gap-4">
                {automationId ? (
                    <Link
                        href={`/automations/${automationId}/edit`}
                        className="inline-flex items-center gap-1.5 text-sm text-muted-foreground hover:text-foreground"
                    >
                        <Workflow className="size-4" /> {t('automations.rule.openInEditor')}
                    </Link>
                ) : (
                    <p className="text-sm text-muted-foreground">{t('automations.rule.savesAs')}</p>
                )}
                <Button type="submit" disabled={form.processing}>
                    {form.processing && <LoaderCircle className="animate-spin" />}
                    {automationId ? t('automations.rule.save') : t('automations.rule.create')}
                </Button>
            </div>
        </form>
    );
}

function Sentence({ children }: { children: ReactNode }) {
    return <p className="text-[15px] leading-9">{children}</p>;
}

/** A value inside the sentence that opens its own small editor. */
function Token({
    name,
    label,
    invalid = false,
    wide = false,
    children,
}: {
    /** What the word chooses, for screen readers: the sentence around it is not part of the button. */
    name: string;
    label: string;
    invalid?: boolean;
    wide?: boolean;
    children: ReactNode;
}) {
    return (
        <Popover>
            <PopoverTrigger asChild>
                <button
                    type="button"
                    aria-label={`${name}: ${label}`}
                    aria-invalid={invalid}
                    className={cn(
                        'inline-flex max-w-full items-center gap-1 rounded-md border border-brand/30 bg-brand-soft px-2 py-0.5 align-baseline leading-6 font-medium text-brand transition-colors outline-none hover:border-brand focus-visible:ring-[3px] focus-visible:ring-ring/50 data-[state=open]:border-brand',
                        invalid && 'border-destructive/60 bg-destructive/10 text-destructive',
                    )}
                >
                    <span className="truncate">{label}</span>
                    <ChevronDown className="size-3.5 shrink-0 opacity-60" />
                </button>
            </PopoverTrigger>
            <PopoverContent align="start" aria-label={name} className={cn('p-4', wide ? 'w-96' : 'w-80')}>
                {children}
            </PopoverContent>
        </Popover>
    );
}

function Option({
    checked,
    onCheckedChange,
    label,
    children,
}: {
    checked: boolean;
    onCheckedChange: (checked: boolean) => void;
    label: string;
    children: ReactNode;
}) {
    return (
        <div className="flex items-start gap-4 p-5">
            <Switch checked={checked} onCheckedChange={onCheckedChange} aria-label={label} className="mt-2" />
            <div className="grid min-w-0 flex-1 gap-0.5">
                <span className="text-sm font-medium">{label}</span>
                {children}
            </div>
        </div>
    );
}
