import { X } from 'lucide-react';
import { useState, type KeyboardEvent } from 'react';

import { TagChip } from '@/components/tag-chip';
import { Label } from '@/components/ui/label';
import { t } from '@/lib/i18n';
import { cn, noPasswordManager } from '@/lib/utils';
import { tagColors, type Tag, type TagChoice, type TagColor } from '@/types/tags';

const MAX_LENGTH = 32;

interface Props {
    id: string;
    value: TagChoice[];
    options: Tag[];
    error?: string;
    onChange: (tags: TagChoice[]) => void;
}

export function TagInput({ id, value, options, error, onChange }: Props) {
    const [draft, setDraft] = useState('');
    const chosen = new Set(value.map((tag) => tag.name.toLowerCase()));
    const suggestions = options.filter((option) => !chosen.has(option.name.toLowerCase()));

    // Commas separate tags however they arrive: typed, pasted, or from a keyboard that sends no key event.
    function add(text: string) {
        const next = [...value];
        const taken = new Set(chosen);

        for (const part of text.split(',')) {
            const name = part.trim().slice(0, MAX_LENGTH);

            if (name === '' || taken.has(name.toLowerCase())) {
                continue;
            }

            const existing = options.find((option) => option.name.toLowerCase() === name.toLowerCase());
            next.push(existing ? { name: existing.name, color: existing.color } : { name, color: colorFor(name) });
            taken.add(name.toLowerCase());
        }

        setDraft('');

        if (next.length > value.length) {
            onChange(next);
        }
    }

    function type(text: string) {
        if (!text.includes(',')) {
            setDraft(text);
            return;
        }

        const complete = text.slice(0, text.lastIndexOf(','));
        add(complete);
        setDraft(text.slice(text.lastIndexOf(',') + 1));
    }

    function recolor(index: number) {
        onChange(
            value.map((tag, position) =>
                position === index
                    ? { ...tag, color: tagColors[(tagColors.indexOf(tag.color) + 1) % tagColors.length] }
                    : tag,
            ),
        );
    }

    function onKeyDown(event: KeyboardEvent<HTMLInputElement>) {
        if (event.key === 'Enter' || event.key === ',') {
            event.preventDefault();
            add(draft);
        } else if (event.key === 'Backspace' && draft === '' && value.length > 0) {
            onChange(value.slice(0, -1));
        }
    }

    return (
        <div className="grid content-start gap-2">
            <Label htmlFor={id}>{t('monitors.tags.label')}</Label>
            <div
                className={cn(
                    'flex min-h-9 w-full flex-wrap items-center gap-1.5 rounded-md border border-input bg-transparent px-2 py-1.5 shadow-xs transition-[color,box-shadow] focus-within:border-ring focus-within:ring-[3px] focus-within:ring-ring/50 dark:bg-input/30',
                    error && 'border-destructive',
                )}
            >
                {value.map((tag, index) => (
                    <TagChip key={tag.name.toLowerCase()} color={tag.color} className="h-6 gap-1.5 pr-1 pl-1.5">
                        <button
                            type="button"
                            onClick={() => recolor(index)}
                            aria-label={t('monitors.tags.recolor', {
                                name: tag.name,
                                color: t(`monitors.tags.color.${tag.color}`),
                            })}
                            className="size-3 shrink-0 rounded-full bg-current outline-none focus-visible:ring-2 focus-visible:ring-ring"
                        />
                        <span className="truncate">{tag.name}</span>
                        <button
                            type="button"
                            onClick={() => onChange(value.filter((_, position) => position !== index))}
                            aria-label={t('monitors.tags.remove', { name: tag.name })}
                            className="flex size-4 shrink-0 items-center justify-center rounded-full opacity-70 outline-none hover:opacity-100 focus-visible:opacity-100 focus-visible:ring-2 focus-visible:ring-ring"
                        >
                            <X className="size-3" />
                        </button>
                    </TagChip>
                ))}
                <input
                    id={id}
                    value={draft}
                    list={`${id}-options`}
                    maxLength={MAX_LENGTH}
                    placeholder={value.length === 0 ? t('monitors.tags.placeholder') : undefined}
                    aria-invalid={Boolean(error)}
                    aria-describedby={error ? `${id}-error` : `${id}-hint`}
                    onChange={(event) => type(event.target.value)}
                    onKeyDown={onKeyDown}
                    onBlur={() => add(draft)}
                    {...noPasswordManager}
                    className="h-6 min-w-24 flex-1 bg-transparent px-1 text-base outline-none placeholder:text-muted-foreground md:text-sm"
                />
                <datalist id={`${id}-options`}>
                    {suggestions.map((option) => (
                        <option key={option.id} value={option.name} />
                    ))}
                </datalist>
            </div>
            {error ? (
                <p id={`${id}-error`} className="text-sm text-destructive">
                    {error}
                </p>
            ) : (
                <p id={`${id}-hint`} className="text-sm text-muted-foreground">
                    {t('monitors.tags.hint')}
                </p>
            )}
        </div>
    );
}

function colorFor(name: string): TagColor {
    const lower = name.toLowerCase();
    let sum = 0;

    for (let index = 0; index < lower.length; index++) {
        sum += lower.charCodeAt(index);
    }

    return tagColors[sum % tagColors.length];
}
