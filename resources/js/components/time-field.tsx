import { SelectInput } from '@/components/select-input';
import { Label } from '@/components/ui/label';
import { timeOptions } from '@/lib/format';
import { t } from '@/lib/i18n';
import { cn } from '@/lib/utils';

const locale = () => (typeof document === 'undefined' ? 'en' : document.documentElement.lang || 'en');
const pad = (value: number) => String(value).padStart(2, '0');

function hourLabel(hour: number): string {
    const { hourCycle } = timeOptions();

    return new Intl.DateTimeFormat(locale(), {
        hour: hourCycle === 'h23' ? '2-digit' : 'numeric',
        hourCycle,
        timeZone: 'UTC',
    })
        .format(Date.UTC(2024, 0, 1, hour))
        .replace(/^24/, '00');
}

interface PickerProps {
    hour: number;
    minute: number;
    onChange: (hour: number, minute: number) => void;
    disabled?: boolean;
    /** The id of the hour, for a label to point at. */
    id?: string;
    invalid?: boolean;
    describedBy?: string;
}

/** An hour and a minute to pick, the hour named by the clock from the profile. Minutes go by five. */
export function TimePicker({ hour, minute, onChange, disabled, id, invalid, describedBy }: PickerProps) {
    const minutes = [...new Set([...Array.from({ length: 12 }, (_, index) => index * 5), minute])].sort(
        (a, b) => a - b,
    );

    return (
        <span className="flex items-center gap-2">
            <SelectInput
                id={id}
                aria-label={t('dateTime.hour')}
                aria-invalid={invalid || undefined}
                aria-describedby={describedBy}
                className="font-mono"
                contentClassName="font-mono"
                value={String(hour)}
                disabled={disabled}
                options={Array.from({ length: 24 }, (_, option) => ({
                    value: String(option),
                    label: hourLabel(option),
                }))}
                onChange={(next) => onChange(Number(next), minute)}
            />
            <span className="text-muted-foreground">:</span>
            <SelectInput
                aria-label={t('dateTime.minute')}
                aria-invalid={invalid || undefined}
                className="font-mono"
                contentClassName="font-mono"
                value={String(minute)}
                disabled={disabled}
                options={minutes.map((option) => ({ value: String(option), label: pad(option) }))}
                onChange={(next) => onChange(hour, Number(next))}
            />
        </span>
    );
}

interface Props {
    name: string;
    label: string;
    hint?: string;
    error?: string;
    /** The time of day as `09:00`. */
    value: string;
    onChange: (value: string) => void;
    className?: string;
}

/** A time of day, shown in the clock from the profile, which the browser's own time field does not follow. */
export function TimeField({ name, label, hint, error, value, onChange, className }: Props) {
    const [hour = 0, minute = 0] = value.split(':').map(Number);
    const describedBy = error ? `${name}-error` : hint ? `${name}-hint` : undefined;

    return (
        <div className={cn('grid content-start gap-2', className)}>
            <Label htmlFor={name}>{label}</Label>
            <TimePicker
                id={name}
                hour={hour || 0}
                minute={minute || 0}
                invalid={Boolean(error)}
                describedBy={describedBy}
                onChange={(nextHour, nextMinute) => onChange(`${pad(nextHour)}:${pad(nextMinute)}`)}
            />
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
