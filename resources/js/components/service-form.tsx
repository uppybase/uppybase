import { SelectInput } from '@/components/select-input';
import { Link, useForm } from '@inertiajs/react';
import { Plus, Star, Trash2, TriangleAlert } from 'lucide-react';
import { useState } from 'react';
import type { FormEvent } from 'react';

import { Field } from '@/components/field';
import { NamePicker } from '@/components/name-picker';
import { Section } from '@/components/section';
import { Segmented } from '@/components/segmented';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { WithTooltip } from '@/components/ui/tooltip';
import { WindowedList } from '@/components/windowed-list';
import { keepErrorsInView } from '@/lib/form';
import { t } from '@/lib/i18n';
import { matchesMonitor } from '@/lib/monitors';
import { cn } from '@/lib/utils';
import type { MonitorGroup } from '@/types';
import type {
    Impact,
    KindOption,
    Requirement,
    RoleData,
    RoleKind,
    ServiceData,
    ServiceMonitorOption,
    ServiceOption,
} from '@/types/services';

/** Matches the longest name the server accepts for a service, a role or a group. */
const NAME_MAX_LENGTH = 64;
/** A role's monitor list gets a filter once it is longer than this. */
const FILTER_FROM = 8;
/** What a monitor measures in a role's list, until it has been drawn. */
const OPTION_HEIGHT = 36;

interface Props {
    service: ServiceData;
    monitors: ServiceMonitorOption[];
    services: ServiceOption[];
    groupOptions: MonitorGroup[];
    kinds: KindOption[];
    submitLabel: string;
}

export function ServiceForm({ service, monitors, services, groupOptions, kinds, submitLabel }: Props) {
    const form = useForm<ServiceData>({
        name: service.name,
        group: service.group,
        roles: service.roles,
        depends_on: service.depends_on,
    });
    const { data } = form;
    const errors = form.errors as Record<string, string | undefined>;
    const cancelHref = service.id ? `/services/${service.id}` : '/services';
    const picked = new Set(data.roles.flatMap((role) => role.monitors.map((monitor) => monitor.id)));
    const environments = [
        ...new Set(
            monitors.filter((monitor) => picked.has(monitor.id)).flatMap((monitor) => monitor.environment ?? []),
        ),
    ].sort();

    function submit(event: FormEvent) {
        event.preventDefault();

        if (service.id) {
            form.put(`/services/${service.id}`, keepErrorsInView);
        } else {
            form.post('/services', keepErrorsInView);
        }
    }

    function setRole(index: number, role: RoleData) {
        form.setData(
            'roles',
            data.roles.map((existing, position) => (position === index ? role : existing)),
        );
    }

    function addRole() {
        const kind = kinds.find((option) => !data.roles.some((role) => role.kind === option.kind)) ?? kinds[0];

        form.setData('roles', [
            ...data.roles,
            {
                id: null,
                kind: kind.kind,
                name: '',
                impact: kind.impact,
                requirement: kind.requirement,
                min_up: null,
                external: false,
                monitors: [],
            },
        ]);
    }

    return (
        <form onSubmit={submit} className="grid gap-6">
            <Section title={t('services.form.details')}>
                <Field
                    name="name"
                    label={t('services.form.name')}
                    placeholder={t('services.form.namePlaceholder')}
                    maxLength={NAME_MAX_LENGTH}
                    value={data.name}
                    error={errors.name}
                    onChange={(event) => form.setData('name', event.target.value)}
                />
                <NamePicker
                    id="group"
                    label={t('monitors.group.label')}
                    hint={t('services.form.groupHint')}
                    placeholder={t('monitors.group.placeholder')}
                    value={data.group}
                    options={groupOptions.map((group) => group.name)}
                    maxLength={NAME_MAX_LENGTH}
                    error={errors.group}
                    onChange={(group) => form.setData('group', group)}
                />
            </Section>

            <Section title={t('services.form.roles')} description={t('services.form.rolesHint')}>
                {errors.roles && <p className="text-sm text-destructive">{errors.roles}</p>}

                {data.roles.map((role, index) => (
                    <RoleCard
                        key={role.id ?? `new-${index}`}
                        index={index}
                        role={role}
                        kinds={kinds}
                        monitors={monitors}
                        errors={errors}
                        onChange={(next) => setRole(index, next)}
                        onRemove={() =>
                            form.setData(
                                'roles',
                                data.roles.filter((_, position) => position !== index),
                            )
                        }
                    />
                ))}

                <div>
                    <Button type="button" variant="outline" size="sm" onClick={addRole}>
                        <Plus /> {t('services.form.addRole')}
                    </Button>
                </div>
            </Section>

            {services.length > 0 && (
                <Section title={t('services.form.dependsOn')} description={t('services.form.dependsOnHint')}>
                    <ul className="grid gap-1 rounded-md border p-1">
                        {services.map((other) => {
                            const index = data.depends_on.findIndex((chosen) => chosen.id === other.id);
                            const chosen = data.depends_on[index];
                            const error = errors[`depends_on.${index}`];

                            return (
                                <li key={other.id} className="rounded-md px-2 hover:bg-accent">
                                    <div className="flex flex-wrap items-center gap-x-3">
                                        <label
                                            className={cn(
                                                'flex min-w-0 flex-1 cursor-pointer items-center gap-3 py-2',
                                                other.needs_this && 'cursor-not-allowed opacity-60',
                                            )}
                                        >
                                            <Checkbox
                                                checked={Boolean(chosen)}
                                                disabled={other.needs_this && !chosen}
                                                onCheckedChange={(checked) =>
                                                    form.setData(
                                                        'depends_on',
                                                        checked === true
                                                            ? [...data.depends_on, { id: other.id, impact: 'critical' }]
                                                            : data.depends_on.filter((item) => item.id !== other.id),
                                                    )
                                                }
                                            />
                                            <span className="truncate text-sm font-medium">{other.name}</span>
                                            {other.needs_this && (
                                                <span className="shrink-0 text-xs text-subtle">
                                                    {t('services.form.needsThis')}
                                                </span>
                                            )}
                                        </label>
                                        {chosen && (
                                            <div className="flex flex-wrap items-center gap-2 pb-2 sm:pb-0">
                                                <span className="text-xs text-muted-foreground">
                                                    {t('services.form.dependencyImpact')}
                                                </span>
                                                <Segmented<Impact>
                                                    label={t('services.form.dependencyImpactFor', { name: other.name })}
                                                    value={chosen.impact}
                                                    options={[
                                                        { value: 'critical', label: t('services.status.down') },
                                                        { value: 'supporting', label: t('services.status.degraded') },
                                                    ]}
                                                    onChange={(impact) =>
                                                        form.setData(
                                                            'depends_on',
                                                            data.depends_on.map((item) =>
                                                                item.id === other.id ? { ...item, impact } : item,
                                                            ),
                                                        )
                                                    }
                                                />
                                            </div>
                                        )}
                                    </div>
                                    {error && <p className="pb-2 text-sm text-destructive">{error}</p>}
                                </li>
                            );
                        })}
                    </ul>
                </Section>
            )}

            {environments.length > 1 && (
                <p
                    role="status"
                    className="flex items-start gap-2 rounded-xl border border-status-degraded/40 bg-status-degraded/10 px-4 py-3 text-sm"
                >
                    <TriangleAlert className="mt-0.5 size-4 shrink-0 text-status-degraded" />
                    {t('services.form.mixedEnvironments', { names: environments.join(', ') })}
                </p>
            )}

            <div className="flex justify-end gap-2">
                <Button variant="ghost" asChild>
                    <Link href={cancelHref}>{t('services.cancel')}</Link>
                </Button>
                <Button type="submit" disabled={form.processing}>
                    {submitLabel}
                </Button>
            </div>
        </form>
    );
}

interface RoleCardProps {
    index: number;
    role: RoleData;
    kinds: KindOption[];
    monitors: ServiceMonitorOption[];
    errors: Record<string, string | undefined>;
    onChange: (role: RoleData) => void;
    onRemove: () => void;
}

function RoleCard({ index, role, kinds, monitors, errors, onChange, onRemove }: RoleCardProps) {
    const kind = kinds.find((option) => option.kind === role.kind) ?? kinds[0];
    const count = role.monitors.length;
    const minimum = minimumOf(role);
    const field = (name: string) => `roles-${index}-${name}`;

    const impacts: { value: Impact; label: string }[] = [
        { value: 'critical', label: t('services.impact.critical') },
        { value: 'supporting', label: t('services.impact.supporting') },
    ];
    const requirements: { value: Requirement; label: string }[] = [
        { value: 'redundant', label: t('services.requirement.redundant') },
        { value: 'quorum', label: t('services.requirement.quorum') },
        { value: 'custom', label: t('services.requirement.custom') },
        { value: 'all', label: t('services.requirement.all') },
    ];

    function chooseKind(next: RoleKind) {
        const option = kinds.find((candidate) => candidate.kind === next) ?? kind;

        onChange({
            ...role,
            kind: next,
            impact: option.impact,
            requirement: count >= 3 ? option.requirement_for_many : option.requirement,
            min_up: null,
        });
    }

    // Chosen monitors lead the list as it opens; they stay put while ticking, so rows don't jump under the pointer.
    const [leading] = useState(() => new Set(role.monitors.map((monitor) => monitor.id)));
    const [query, setQuery] = useState('');
    const listed = [...monitors]
        .sort((a, b) => Number(leading.has(b.id)) - Number(leading.has(a.id)))
        .filter((monitor) => matchesMonitor(monitor, query));
    const members = new Map(role.monitors.map((monitor) => [monitor.id, monitor]));

    function toggle(id: string, checked: boolean) {
        onChange({
            ...role,
            monitors: checked
                ? [...role.monitors, { id, primary: false }]
                : role.monitors.filter((monitor) => monitor.id !== id),
        });
    }

    function togglePrimary(id: string) {
        onChange({
            ...role,
            monitors: role.monitors.map((monitor) => ({
                ...monitor,
                primary: monitor.id === id ? !monitor.primary : false,
            })),
        });
    }

    return (
        <fieldset className="grid gap-4 rounded-lg border p-4">
            <legend className="sr-only">{role.name || kind.label}</legend>

            <div className="flex flex-wrap items-end gap-3">
                <div className="grid min-w-40 flex-1 content-start gap-2">
                    <Label htmlFor={field('kind')}>{t('services.form.kind')}</Label>
                    <SelectInput
                        id={field('kind')}
                        value={role.kind}
                        onChange={chooseKind}
                        className="w-full"
                        options={kinds.map((option) => ({ value: option.kind, label: option.label }))}
                    />
                </div>
                <div className="grid min-w-40 flex-1 content-start gap-2">
                    <Label htmlFor={field('name')}>{t('services.form.roleName')}</Label>
                    <Input
                        id={field('name')}
                        value={role.name}
                        maxLength={NAME_MAX_LENGTH}
                        placeholder={kind.label}
                        onChange={(event) => onChange({ ...role, name: event.target.value })}
                    />
                </div>
                <WithTooltip label={t('services.form.removeRole')}>
                    <Button
                        type="button"
                        variant="ghost"
                        size="icon-sm"
                        aria-label={t('services.form.removeRole')}
                        onClick={onRemove}
                    >
                        <Trash2 />
                    </Button>
                </WithTooltip>
            </div>

            {role.kind === 'front_door' && (
                <p className="text-sm text-muted-foreground">{t('services.form.frontDoorHint')}</p>
            )}

            <div className="grid gap-2">
                <span className="text-sm font-medium">{t('services.form.impact')}</span>
                <div>
                    <Segmented<Impact>
                        label={t('services.form.impact')}
                        value={role.impact}
                        options={impacts}
                        onChange={(impact) => onChange({ ...role, impact })}
                    />
                </div>
                <p className="text-sm text-muted-foreground">{t(`services.impact.${role.impact}Hint`)}</p>
            </div>

            <div className="grid min-w-0 grid-cols-1 gap-2">
                <div className="flex flex-wrap items-center justify-between gap-2">
                    <span className="text-sm font-medium">
                        {t('services.form.monitors')}{' '}
                        <span className="font-normal text-muted-foreground">
                            {t('services.form.chosen', { count })}
                        </span>
                    </span>
                    {monitors.length > FILTER_FROM && (
                        <Input
                            type="search"
                            value={query}
                            aria-label={t('services.form.filter')}
                            placeholder={t('services.form.filter')}
                            onChange={(event) => setQuery(event.target.value)}
                            className="h-8 w-48"
                        />
                    )}
                </div>
                <div
                    aria-invalid={Boolean(errors[`roles.${index}.monitors`])}
                    className="relative max-h-64 overflow-y-auto rounded-md border p-1"
                >
                    {listed.length === 0 && (
                        <p className="px-2 py-2 text-sm text-muted-foreground">
                            {t(monitors.length === 0 ? 'services.form.noMonitors' : 'services.form.noMatch')}
                        </p>
                    )}
                    <WindowedList items={listed} rowHeight={OPTION_HEIGHT} rowsClassName="grid grid-cols-1 gap-1">
                        {(monitor) => {
                            const member = members.get(monitor.id);
                            const isTaken = monitor.service !== null;

                            return (
                                <div
                                    role="listitem"
                                    key={monitor.id}
                                    className="flex items-center gap-2 rounded-md px-2 hover:bg-accent"
                                >
                                    <label
                                        className={cn(
                                            'flex min-w-0 flex-1 cursor-pointer items-center gap-3 py-2',
                                            isTaken && 'cursor-not-allowed opacity-60',
                                        )}
                                    >
                                        <Checkbox
                                            checked={Boolean(member)}
                                            disabled={isTaken}
                                            onCheckedChange={(checked) => toggle(monitor.id, checked === true)}
                                        />
                                        <span className="truncate text-sm font-medium">{monitor.name}</span>
                                        <span className="shrink-0 font-mono text-xs text-subtle">
                                            {isTaken
                                                ? t('services.form.inService', { name: monitor.service ?? '' })
                                                : t(`monitors.kind.${monitor.kind}`)}
                                        </span>
                                    </label>
                                    {member && count > 1 && (
                                        <button
                                            type="button"
                                            aria-pressed={member.primary}
                                            onClick={() => togglePrimary(monitor.id)}
                                            className={cn(
                                                'inline-flex shrink-0 items-center gap-1 rounded-md px-2 py-1 text-xs font-medium text-muted-foreground outline-none hover:text-foreground focus-visible:ring-[3px] focus-visible:ring-ring/50',
                                                member.primary && 'bg-brand-soft text-brand hover:text-brand',
                                            )}
                                        >
                                            <Star className="size-3" /> {t('services.form.primary')}
                                        </button>
                                    )}
                                </div>
                            );
                        }}
                    </WindowedList>
                </div>
                {errors[`roles.${index}.monitors`] ? (
                    <p className="text-sm text-destructive">{errors[`roles.${index}.monitors`]}</p>
                ) : (
                    role.monitors.some((monitor) => monitor.primary) && (
                        <p className="text-sm text-muted-foreground">{t('services.form.primaryHint')}</p>
                    )
                )}
            </div>

            {count > 1 && (
                <div className="grid gap-2">
                    <span className="text-sm font-medium">{t('services.form.requirement')}</span>
                    <div className="flex flex-wrap items-center gap-3">
                        <Segmented<Requirement>
                            label={t('services.form.requirement')}
                            value={role.requirement}
                            options={requirements}
                            onChange={(requirement) =>
                                onChange({
                                    ...role,
                                    requirement,
                                    min_up: requirement === 'custom' ? (role.min_up ?? Math.min(2, count)) : null,
                                })
                            }
                        />
                        {role.requirement === 'custom' && (
                            <Input
                                type="number"
                                min={1}
                                max={count}
                                aria-label={t('services.form.minUp')}
                                aria-invalid={Boolean(errors[`roles.${index}.min_up`])}
                                value={role.min_up ?? ''}
                                onChange={(event) =>
                                    onChange({
                                        ...role,
                                        min_up: event.target.value === '' ? null : Number(event.target.value),
                                    })
                                }
                                className="w-20"
                            />
                        )}
                    </div>
                    {errors[`roles.${index}.min_up`] ? (
                        <p className="text-sm text-destructive">{errors[`roles.${index}.min_up`]}</p>
                    ) : (
                        <p className="text-sm text-muted-foreground">
                            {t('services.form.requirementMeans', { minimum, total: count })}
                        </p>
                    )}
                </div>
            )}

            <label className="flex cursor-pointer items-center gap-3">
                <Checkbox
                    checked={role.external}
                    onCheckedChange={(checked) => onChange({ ...role, external: checked === true })}
                />
                <span className="text-sm">{t('services.form.external')}</span>
            </label>
        </fieldset>
    );
}

/** How many monitors the role needs, as the server will work it out. */
function minimumOf(role: RoleData): number {
    const count = role.monitors.length;
    const minimum = {
        redundant: 1,
        quorum: Math.floor(count / 2) + 1,
        custom: role.min_up ?? 1,
        all: count,
    }[role.requirement];

    return Math.max(1, Math.min(minimum, Math.max(count, 1)));
}
