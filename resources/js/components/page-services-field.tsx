import { ArrowDown, ArrowUp } from 'lucide-react';

import { Field } from '@/components/field';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import { Input } from '@/components/ui/input';
import { WithTooltip } from '@/components/ui/tooltip';
import { t } from '@/lib/i18n';
import type { PagePart, PageService, PageServiceOption } from '@/types';

interface Props {
    services: PageServiceOption[];
    selected: PageService[];
    errors: Partial<Record<string, string>>;
    onChange: (selected: PageService[]) => void;
}

/** The services on a status page, and for each what visitors may see of it. Everything inside starts hidden. */
export function PageServicesField({ services, selected, errors, onChange }: Props) {
    const optionOf = (id: string) => services.find((service) => service.id === id);
    const placed = selected.filter((service) => optionOf(service.id));
    const others = services.filter((service) => !selected.some(({ id }) => id === service.id));

    function change(id: string, changes: Partial<PageService>) {
        onChange(selected.map((service) => (service.id === id ? { ...service, ...changes } : service)));
    }

    function move(index: number, by: -1 | 1) {
        const moved = [...placed];
        [moved[index], moved[index + by]] = [moved[index + by], moved[index]];

        onChange(moved);
    }

    return (
        <div className="grid gap-4">
            {placed.length > 0 && (
                <ol className="grid gap-3">
                    {placed.map((service, index) => {
                        const option = optionOf(service.id) as PageServiceOption;
                        // Errors are named after the place in the submitted list.
                        const at = `services.${selected.indexOf(service)}`;

                        return (
                            <li key={service.id} className="grid gap-4 rounded-lg border bg-background p-4">
                                <div className="flex items-center gap-3">
                                    <label className="flex min-w-0 cursor-pointer items-center gap-3">
                                        <Checkbox
                                            checked
                                            onCheckedChange={() =>
                                                onChange(selected.filter(({ id }) => id !== service.id))
                                            }
                                        />
                                        <span className="truncate text-sm font-medium">{option.name}</span>
                                    </label>
                                    {placed.length > 1 && (
                                        <span className="ml-auto flex shrink-0">
                                            <WithTooltip label={t('statusPages.form.up')}>
                                                <Button
                                                    type="button"
                                                    variant="ghost"
                                                    size="icon-sm"
                                                    disabled={index === 0}
                                                    aria-label={t('statusPages.form.moveUp', { name: option.name })}
                                                    onClick={() => move(index, -1)}
                                                >
                                                    <ArrowUp />
                                                </Button>
                                            </WithTooltip>
                                            <WithTooltip label={t('statusPages.form.down')}>
                                                <Button
                                                    type="button"
                                                    variant="ghost"
                                                    size="icon-sm"
                                                    disabled={index === placed.length - 1}
                                                    aria-label={t('statusPages.form.moveDown', { name: option.name })}
                                                    onClick={() => move(index, 1)}
                                                >
                                                    <ArrowDown />
                                                </Button>
                                            </WithTooltip>
                                        </span>
                                    )}
                                </div>
                                <Field
                                    name={`${at}.public_name`}
                                    label={t('statusPages.services.publicName')}
                                    hint={t('statusPages.services.publicNameHint', { name: option.name })}
                                    placeholder={option.name}
                                    maxLength={64}
                                    value={service.public_name ?? ''}
                                    error={errors[`${at}.public_name`]}
                                    onChange={(event) => change(service.id, { public_name: event.target.value })}
                                />
                                <Parts
                                    at={at}
                                    option={option}
                                    selected={service.roles}
                                    errors={errors}
                                    onChange={(roles) => change(service.id, { roles })}
                                />
                            </li>
                        );
                    })}
                </ol>
            )}
            {others.length > 0 && (
                <ul className="grid gap-1">
                    {others.map((service) => (
                        <li key={service.id}>
                            <label className="flex cursor-pointer items-center gap-3 rounded-md px-2 py-2 hover:bg-accent">
                                <Checkbox
                                    checked={false}
                                    onCheckedChange={() =>
                                        onChange([...selected, { id: service.id, public_name: '', roles: [] }])
                                    }
                                />
                                <span className="text-sm font-medium">{service.name}</span>
                            </label>
                        </li>
                    ))}
                </ul>
            )}
        </div>
    );
}

function Parts({
    at,
    option,
    selected,
    errors,
    onChange,
}: {
    at: string;
    option: PageServiceOption;
    selected: PagePart[];
    errors: Partial<Record<string, string>>;
    onChange: (selected: PagePart[]) => void;
}) {
    return (
        <fieldset className="grid gap-2">
            <legend className="text-sm font-medium">{t('statusPages.services.parts')}</legend>
            <p className="text-sm text-muted-foreground">{t('statusPages.services.partsHint')}</p>
            <ul className="grid gap-1">
                {option.roles.map((role) => {
                    const part = selected.find(({ id }) => id === role.id);
                    const error = part && errors[`${at}.roles.${selected.indexOf(part)}.public_name`];

                    return (
                        <li key={role.id} className="grid gap-1 sm:grid-cols-2 sm:items-center">
                            <label className="flex cursor-pointer items-center gap-3 py-1.5">
                                <Checkbox
                                    checked={part !== undefined}
                                    onCheckedChange={(checked) =>
                                        onChange(
                                            checked === true
                                                ? [...selected, { id: role.id, public_name: '' }]
                                                : selected.filter(({ id }) => id !== role.id),
                                        )
                                    }
                                />
                                <span className="truncate text-sm">{role.name}</span>
                                {!part && (
                                    <span className="text-xs text-subtle">{t('statusPages.services.hidden')}</span>
                                )}
                            </label>
                            {part && (
                                <div className="grid gap-1">
                                    <Input
                                        aria-label={t('statusPages.services.partName', { name: role.name })}
                                        aria-invalid={Boolean(error)}
                                        placeholder={role.name}
                                        maxLength={64}
                                        value={part.public_name ?? ''}
                                        onChange={(event) =>
                                            onChange(
                                                selected.map((other) =>
                                                    other.id === role.id
                                                        ? { ...other, public_name: event.target.value }
                                                        : other,
                                                ),
                                            )
                                        }
                                    />
                                    {error && <p className="text-sm text-destructive">{error}</p>}
                                </div>
                            )}
                        </li>
                    );
                })}
            </ul>
        </fieldset>
    );
}
