import { Check } from 'lucide-react';

import { tagTextColors } from '@/components/tag-chip';
import { t } from '@/lib/i18n';
import { cn } from '@/lib/utils';
import { tagColors, type TagColor } from '@/types/tags';

interface Props {
    label: string;
    value: TagColor;
    error?: string;
    onChange: (color: TagColor) => void;
}

/** Native radios underneath, so arrow keys move between swatches and Tab leaves the group. */
export function ColorPicker({ label, value, error, onChange }: Props) {
    return (
        <fieldset className="min-w-0" aria-describedby={error ? 'color-error' : undefined}>
            <legend className="mb-3 text-sm leading-none font-medium">{label}</legend>
            <div className="flex flex-wrap gap-2.5">
                {tagColors.map((color) => (
                    <label key={color} className="cursor-pointer">
                        <input
                            type="radio"
                            name="color"
                            value={color}
                            checked={value === color}
                            onChange={() => onChange(color)}
                            aria-label={t(`monitors.tags.color.${color}`)}
                            className="peer sr-only"
                        />
                        <span
                            aria-hidden
                            className={cn(
                                'flex size-8 items-center justify-center rounded-full bg-current ring-offset-2 ring-offset-background transition-shadow',
                                'peer-checked:ring-2 peer-checked:ring-foreground',
                                'peer-focus-visible:outline-2 peer-focus-visible:outline-offset-5 peer-focus-visible:outline-ring',
                                tagTextColors[color],
                            )}
                        >
                            {value === color && <Check className="size-4 text-background" strokeWidth={3} />}
                        </span>
                    </label>
                ))}
            </div>
            {error && (
                <p id="color-error" className="mt-2 text-sm text-destructive">
                    {error}
                </p>
            )}
        </fieldset>
    );
}
