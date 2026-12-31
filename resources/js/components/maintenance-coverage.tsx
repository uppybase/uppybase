import { useEffect, useState } from 'react';

import { ChoiceList, type Choice } from '@/components/automations/pickers';
import { MonitorChecklist } from '@/components/monitor-checklist';
import { Segmented } from '@/components/segmented';
import { Button } from '@/components/ui/button';
import { Label } from '@/components/ui/label';
import { t } from '@/lib/i18n';
import { labelKinds } from '@/lib/maintenance';
import { xsrfToken } from '@/lib/xsrf';
import type { MonitorOption } from '@/types';
import type { Covers, LabelKind, LabelOptions, MaintenanceSelector, SelectorChoices } from '@/types/maintenance';

interface Props {
    covers: Covers;
    monitorIds: string[];
    choices: SelectorChoices;
    monitors: MonitorOption[];
    labels: LabelOptions;
    /** The selector the window has now, which may name labels that are gone. */
    saved: MaintenanceSelector | null;
    errors: Record<string, string | undefined>;
    onChange: (change: { covers?: Covers; monitor_ids?: string[]; choices?: SelectorChoices }) => void;
}

/** What a maintenance window covers: everything, monitors chosen one by one, or whatever carries these labels. */
export function MaintenanceCoverage({ covers, monitorIds, choices, monitors, labels, saved, errors, onChange }: Props) {
    const count = useMonitorCount(
        covers === 'labels' ? { selector: toSelector(choices), monitor_ids: monitorIds } : null,
    );
    const options = (['all', 'chosen', 'labels'] as const).map((value) => ({
        value,
        label: t(`maintenance.form.covers.${value}`),
    }));

    return (
        <div className="grid gap-4">
            <div>
                <Segmented<Covers>
                    label={t('maintenance.form.monitors')}
                    value={covers}
                    options={options}
                    onChange={(value) => onChange({ covers: value })}
                />
            </div>

            {covers === 'all' && (
                <p className="text-sm text-muted-foreground">{t('maintenance.form.allMonitorsHint')}</p>
            )}

            {covers === 'chosen' &&
                (monitors.length === 0 ? (
                    <p className="text-sm text-muted-foreground">{t('maintenance.form.noMonitors')}</p>
                ) : (
                    <MonitorChecklist
                        monitors={monitors}
                        selected={monitorIds}
                        onChange={(ids) => onChange({ monitor_ids: ids })}
                    />
                ))}

            {covers === 'labels' && (
                <>
                    <p className="text-sm text-muted-foreground">{t('maintenance.form.labelsHint')}</p>
                    <LabelChoices
                        labels={labels}
                        choices={choices}
                        saved={saved}
                        errors={errors}
                        onChange={(next) => onChange({ choices: next })}
                    />
                    {monitorIds.length > 0 && (
                        <div className="flex flex-wrap items-center gap-2 text-sm text-muted-foreground">
                            <span>
                                {monitorIds.length === 1
                                    ? t('maintenance.form.alsoChosen.one')
                                    : t('maintenance.form.alsoChosen.other', { count: monitorIds.length })}
                            </span>
                            <Button
                                type="button"
                                variant="ghost"
                                size="sm"
                                onClick={() => onChange({ monitor_ids: [] })}
                            >
                                {t('maintenance.form.alsoChosen.remove')}
                            </Button>
                        </div>
                    )}
                    <p aria-live="polite" className="min-h-5 font-mono text-xs">
                        {count === 0 && (
                            <span className="text-status-degraded">{t('maintenance.form.matches.none')}</span>
                        )}
                        {count === 1 && t('maintenance.form.matches.one')}
                        {count !== null && count > 1 && t('maintenance.form.matches.other', { count })}
                    </p>
                </>
            )}

            {(errors.selector ?? errors.monitor_ids) && (
                <p className="text-sm text-destructive">{errors.selector ?? errors.monitor_ids}</p>
            )}
        </div>
    );
}

/** Tags, groups, environments and services to pick monitors by. */
export function LabelChoices({
    labels,
    choices,
    saved,
    errors,
    onChange,
}: Pick<Props, 'labels' | 'choices' | 'saved' | 'errors'> & { onChange: (choices: SelectorChoices) => void }) {
    return (
        <div className="grid gap-4 sm:grid-cols-2">
            {labelKinds.map((kind) => (
                <div key={kind} className="grid content-start gap-2">
                    <Label asChild>
                        <span>{t(`maintenance.form.labels.${kind}`)}</span>
                    </Label>
                    <ChoiceList
                        label={t(`maintenance.form.labels.${kind}`)}
                        choices={[...goneChoices(kind, saved), ...labels[kind]]}
                        selected={choices[kind]}
                        onChange={(selected) => onChange({ ...choices, [kind]: selected })}
                        empty={t(`maintenance.form.noLabels.${kind}`)}
                    />
                    {errors[`selector.${kind}`] && (
                        <p className="text-sm text-destructive">{errors[`selector.${kind}`]}</p>
                    )}
                </div>
            ))}
        </div>
    );
}

/** What the server is asked for: a kind of label nobody chose from does not matter. */
export function toSelector(choices: SelectorChoices): Record<LabelKind, string[] | null> {
    const chosen = (names: string[]) => (names.length > 0 ? names : null);

    return {
        tags: chosen(choices.tags),
        groups: chosen(choices.groups),
        environments: chosen(choices.environments),
        services: chosen(choices.services),
    };
}

/** Labels that were deleted stay in the list, so they can be seen and taken off. */
function goneChoices(kind: LabelKind, saved: MaintenanceSelector | null): Choice[] {
    return (saved?.[kind] ?? [])
        .filter((label) => label.is_deleted)
        .map((label) => ({
            id: kind === 'services' ? label.id : label.name,
            name: label.name,
            hint: t('maintenance.deleted'),
        }));
}

/** How many monitors the server counts for this, or null while it has not said. */
function useMonitorCount(question: object | null): number | null {
    const [answer, setAnswer] = useState<{ to: string; count: number } | null>(null);
    const body = question === null ? null : JSON.stringify(question);

    useEffect(() => {
        if (body === null) {
            return;
        }

        const request = new AbortController();
        const timer = setTimeout(() => {
            fetch('/maintenance/preview', {
                method: 'POST',
                credentials: 'same-origin',
                headers: {
                    'Content-Type': 'application/json',
                    Accept: 'application/json',
                    'X-XSRF-TOKEN': xsrfToken(),
                },
                body,
                signal: request.signal,
            })
                .then((response) => (response.ok ? response.json() : Promise.reject(new Error(response.statusText))))
                .then(({ monitor_count }: { monitor_count: number }) => setAnswer({ to: body, count: monitor_count }))
                // Without an answer there is no number to show; saving still says what is wrong.
                .catch(() => {});
        }, 300);

        return () => {
            clearTimeout(timer);
            request.abort();
        };
    }, [body]);

    return body !== null && answer?.to === body ? answer.count : null;
}
