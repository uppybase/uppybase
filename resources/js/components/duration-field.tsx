import { useState } from 'react';

import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { SelectInput } from '@/components/select-input';
import { t } from '@/lib/i18n';

const seconds = { second: 1, minute: 60, hour: 3600, day: 86400 } as const;

export type DurationUnit = keyof typeof seconds;

interface Props {
    name: string;
    label: string;
    hint?: string;
    error?: string;
    /** In seconds, whatever unit it is entered in. */
    value: number | '';
    units: readonly DurationUnit[];
    placeholder?: string;
    onChange: (seconds: number | '') => void;
}

/** A length of time as a number and a unit, for lengths nobody thinks of in seconds. */
export function DurationField({ name, label, hint, error, value, units, placeholder, onChange }: Props) {
    const [chosen, setChosen] = useState<DurationUnit>(() => largestWhole(value, units));
    // A length set elsewhere, such as a default, may not be whole in the unit that was chosen.
    const unit = isWhole(value, chosen) ? chosen : largestWhole(value, units);
    const options = units.includes(unit) ? units : [unit, ...units];
    const describedBy = error ? `${name}-error` : hint ? `${name}-hint` : undefined;

    function changeUnit(next: DurationUnit) {
        setChosen(next);

        if (value !== '') {
            onChange((value / seconds[unit]) * seconds[next]);
        }
    }

    return (
        <div className="grid content-start gap-2">
            <Label htmlFor={name}>{label}</Label>
            <div className="flex gap-2">
                <Input
                    id={name}
                    name={name}
                    type="number"
                    inputMode="numeric"
                    min={1}
                    step={1}
                    placeholder={placeholder}
                    value={value === '' ? '' : value / seconds[unit]}
                    onChange={(event) =>
                        onChange(
                            event.target.value === '' ? '' : Math.round(Number(event.target.value)) * seconds[unit],
                        )
                    }
                    aria-invalid={Boolean(error)}
                    aria-describedby={describedBy}
                    className="min-w-0 flex-1 font-mono"
                />
                <SelectInput<DurationUnit>
                    aria-label={t('duration.unit', { field: label })}
                    value={unit}
                    options={options.map((option) => ({ value: option, label: t(`duration.${option}`) }))}
                    onChange={changeUnit}
                    className="w-28 shrink-0"
                />
            </div>
            {error ? (
                <p id={`${name}-error`} className="text-sm text-destructive">
                    {error}
                </p>
            ) : (
                hint && (
                    <p id={`${name}-hint`} className="text-sm text-muted-foreground">
                        {hint}
                    </p>
                )
            )}
        </div>
    );
}

function isWhole(value: number | '', unit: DurationUnit): boolean {
    return value === '' || value % seconds[unit] === 0;
}

function largestWhole(value: number | '', units: readonly DurationUnit[]): DurationUnit {
    if (value === '') {
        return units[0];
    }

    return units.toReversed().find((unit) => isWhole(value, unit)) ?? 'second';
}
