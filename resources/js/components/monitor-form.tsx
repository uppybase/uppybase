import { Link, useForm } from '@inertiajs/react';
import {
    Cable,
    CalendarClock,
    Globe,
    HeartPulse,
    Plus,
    Radar,
    ShieldCheck,
    Signpost,
    X,
    type LucideIcon,
} from 'lucide-react';
import { useState, type FormEvent, type ReactNode } from 'react';

import { AlertChannelPicker } from '@/components/alert-channel-picker';
import { CronFields } from '@/components/cron-fields';
import { DurationField } from '@/components/duration-field';
import { environmentSuggestions } from '@/components/environment-label';
import { Field } from '@/components/field';
import { NamePicker } from '@/components/name-picker';
import { Section } from '@/components/section';
import { Segmented } from '@/components/segmented';
import { TagInput } from '@/components/tag-input';
import { TextAreaField } from '@/components/text-area-field';
import { Button } from '@/components/ui/button';
import { WithTooltip } from '@/components/ui/tooltip';
import { Checkbox } from '@/components/ui/checkbox';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { keepErrorsInView } from '@/lib/form';
import { timeZoneName } from '@/lib/maintenance';
import { t } from '@/lib/i18n';
import { cn } from '@/lib/utils';
import type {
    Channel,
    DnsRecordType,
    HttpAuthType,
    HttpHeader,
    HttpMethod,
    JsonOperator,
    MonitorEnvironment,
    MonitorFormData,
    MonitorGroup,
    MonitorKind,
} from '@/types';
import type { Tag } from '@/types/tags';

const kinds: { value: MonitorKind; icon: LucideIcon }[] = [
    { value: 'http', icon: Globe },
    { value: 'tcp', icon: Cable },
    { value: 'ping', icon: Radar },
    { value: 'dns', icon: Signpost },
    { value: 'certificate', icon: ShieldCheck },
    { value: 'domain', icon: CalendarClock },
    { value: 'push', icon: HeartPulse },
];

const methods = (['GET', 'HEAD', 'POST', 'PUT', 'PATCH', 'DELETE'] as const).map((value) => ({ value, label: value }));

type AuthChoice = HttpAuthType | 'none';

const jsonOperators = ['equals', 'not_equals', 'contains', 'greater_than', 'less_than'] as const;

const recordTypes = (['A', 'AAAA', 'CNAME', 'MX', 'NS', 'TXT'] as const).map((value) => ({ value, label: value }));

/** What a new push monitor starts from: a daily job that may run an hour late. */
const pushDefaults = { interval_seconds: 86_400, grace_seconds: 3_600, alert_after: 1 };

interface Props {
    monitor: MonitorFormData;
    tagOptions: Tag[];
    groupOptions: MonitorGroup[];
    environmentOptions: MonitorEnvironment[];
    channels: Channel[];
    submitLabel: string;
}

export function MonitorForm({ monitor, tagOptions, groupOptions, environmentOptions, channels, submitLabel }: Props) {
    const form = useForm<MonitorFormData>({
        url: '',
        method: 'GET',
        headers: [],
        body: '',
        auth_type: null,
        auth_username: '',
        auth_password: '',
        auth_token: '',
        accepted_statuses: '',
        retry_interval_seconds: '',
        reminder_minutes: '',
        degraded_after_ms: '',
        certificate_warning_days: '',
        keyword: '',
        max_redirects: '',
        ignore_tls_errors: false,
        keyword_absent: false,
        json_path: '',
        json_operator: 'equals',
        json_value: '',
        host: '',
        port: '',
        record_type: 'A',
        expected: '',
        min_days_remaining: 14,
        cron_expression: '',
        cron_timezone: timeZoneName(),
        max_run_seconds: '',
        ...pushDefaults,
        ...withoutNulls(monitor),
    });
    const { data, errors } = form;
    const isPush = data.kind === 'push';
    const [isScheduled, setIsScheduled] = useState(Boolean(monitor.cron_expression));
    const headers = data.headers ?? [];
    const sendsBody = data.method !== 'GET' && data.method !== 'HEAD';
    const authOptions: { value: AuthChoice; label: string }[] = [
        { value: 'none', label: t('monitors.form.authNone') },
        { value: 'basic', label: t('monitors.form.authBasic') },
        { value: 'bearer', label: t('monitors.form.authBearer') },
    ];
    const headerError = Object.entries(errors as Record<string, string | undefined>).find(([key]) =>
        key.startsWith('headers'),
    )?.[1];
    const tagError = Object.entries(errors as Record<string, string | undefined>).find(([key]) =>
        key.startsWith('tags'),
    )?.[1];

    // A job reports far less often than a site is checked, so the choice brings its own starting point.
    function chooseKind(kind: MonitorKind) {
        const crosses = (kind === 'push') !== isPush;
        const interval = kind === 'push' ? pushDefaults.interval_seconds : monitor.interval_seconds;

        form.setData({ ...data, kind, ...(!monitor.id && crosses ? { interval_seconds: interval } : {}) });
    }

    function submit(event: FormEvent) {
        event.preventDefault();
        form.transform((values) =>
            values.kind === 'push'
                ? {
                      ...values,
                      // A push monitor waits for nothing itself, so the timeout it still carries must not get in the way.
                      timeout_seconds: 10,
                      cron_expression: isScheduled ? values.cron_expression : null,
                      cron_timezone: isScheduled ? values.cron_timezone : null,
                      interval_seconds: isScheduled ? pushDefaults.interval_seconds : values.interval_seconds,
                  }
                : { ...values, cron_expression: null, cron_timezone: null },
        );

        if (monitor.id) {
            form.put(`/monitors/${monitor.id}`, keepErrorsInView);
        } else {
            form.post('/monitors', keepErrorsInView);
        }
    }

    const text = (name: keyof MonitorFormData) => ({
        name,
        value: (data[name] ?? '') as string | number,
        error: errors[name],
        onChange: (event: { target: { value: string } }) => form.setData(name, event.target.value),
    });

    function setHeader(index: number, change: Partial<HttpHeader>) {
        form.setData(
            'headers',
            headers.map((header, at) => (at === index ? { ...header, ...change } : header)),
        );
    }

    const number = (name: keyof MonitorFormData) => ({
        ...text(name),
        type: 'number',
        inputMode: 'numeric' as const,
        className: 'font-mono',
        onChange: (event: { target: { value: string } }) =>
            form.setData(name, event.target.value === '' ? '' : Number(event.target.value)),
    });

    return (
        <form onSubmit={submit} className="grid gap-6">
            <Section title={t('monitors.form.what')}>
                <div
                    role="radiogroup"
                    aria-label={t('monitors.form.what')}
                    className="grid grid-cols-2 gap-2 sm:grid-cols-3"
                >
                    {kinds.map(({ value, icon: Icon }) => (
                        <button
                            key={value}
                            type="button"
                            role="radio"
                            aria-checked={data.kind === value}
                            onClick={() => chooseKind(value)}
                            className={cn(
                                'flex flex-col items-start gap-1 rounded-lg border p-3 text-left transition-colors outline-none hover:border-border-strong focus-visible:ring-[3px] focus-visible:ring-ring/50',
                                data.kind === value && 'border-brand bg-brand-soft hover:border-brand',
                            )}
                        >
                            <span className="flex items-center gap-2 text-sm font-medium">
                                <Icon
                                    className={cn('size-4 text-muted-foreground', data.kind === value && 'text-brand')}
                                />
                                {t(`monitors.kind.${value}`)}
                            </span>
                            <span className="text-xs text-muted-foreground">
                                {t(`monitors.kindDescription.${value}`)}
                            </span>
                        </button>
                    ))}
                </div>
                {errors.kind && <p className="text-sm text-destructive">{errors.kind}</p>}

                <Field
                    {...text('name')}
                    label={t('monitors.form.name')}
                    placeholder={t('monitors.form.namePlaceholder')}
                />

                <TagInput
                    id="tags"
                    value={data.tags}
                    options={tagOptions}
                    error={tagError}
                    onChange={(tags) => form.setData('tags', tags)}
                />

                <div className="grid gap-4 sm:grid-cols-2">
                    <NamePicker
                        id="group"
                        label={t('monitors.group.label')}
                        hint={t('monitors.group.hint')}
                        placeholder={t('monitors.group.placeholder')}
                        value={data.group ?? null}
                        options={groupOptions.map((group) => group.name)}
                        maxLength={64}
                        error={errors.group}
                        onChange={(group) => form.setData('group', group)}
                    />
                    <NamePicker
                        id="environment"
                        label={t('monitors.environment.label')}
                        hint={t('monitors.environment.hint')}
                        placeholder={t('monitors.environment.placeholder')}
                        value={data.environment ?? null}
                        options={environmentSuggestions(environmentOptions.map((environment) => environment.name))}
                        maxLength={32}
                        error={errors.environment}
                        onChange={(environment) => form.setData('environment', environment)}
                    />
                </div>

                {data.kind === 'http' && (
                    <Field
                        {...text('url')}
                        label={t('monitors.form.url')}
                        type="url"
                        placeholder="https://example.com/health"
                        className="font-mono"
                    />
                )}

                {(data.kind === 'tcp' || data.kind === 'certificate') && (
                    <div className="grid gap-4 sm:grid-cols-[1fr_8rem]">
                        <Field
                            {...text('host')}
                            label={t('monitors.form.host')}
                            placeholder="example.com"
                            className="font-mono"
                        />
                        <Field
                            {...number('port')}
                            label={t('monitors.form.port')}
                            placeholder={data.kind === 'certificate' ? '443' : '5432'}
                        />
                    </div>
                )}

                {data.kind === 'ping' && (
                    <Field
                        {...text('host')}
                        label={t('monitors.form.host')}
                        placeholder="example.com"
                        className="font-mono"
                    />
                )}

                {data.kind === 'domain' && (
                    <Field
                        {...text('host')}
                        label={t('monitors.form.registeredDomain')}
                        hint={t('monitors.form.registeredDomainHint')}
                        placeholder="example.com"
                        className="font-mono"
                    />
                )}

                {data.kind === 'dns' && (
                    <>
                        <Field
                            {...text('host')}
                            label={t('monitors.form.hostname')}
                            placeholder="example.com"
                            className="font-mono"
                        />
                        <div className="grid gap-2">
                            <Label>{t('monitors.form.recordType')}</Label>
                            <div>
                                <Segmented<DnsRecordType>
                                    label={t('monitors.form.recordType')}
                                    value={data.record_type}
                                    options={recordTypes}
                                    onChange={(value) => form.setData('record_type', value)}
                                />
                            </div>
                            {errors.record_type && <p className="text-sm text-destructive">{errors.record_type}</p>}
                        </div>
                        <Field
                            {...text('expected')}
                            label={t('monitors.form.expected')}
                            hint={t('monitors.form.expectedHint')}
                            className="font-mono"
                        />
                    </>
                )}

                {(data.kind === 'certificate' || data.kind === 'domain') && (
                    <Suffixed suffix={t('monitors.form.days')}>
                        <Field {...number('min_days_remaining')} label={t('monitors.form.minDaysRemaining')} />
                    </Suffixed>
                )}

                {isPush && !monitor.id && (
                    <p className="text-sm text-muted-foreground">{t('monitors.form.pushHint')}</p>
                )}
            </Section>

            {data.kind === 'http' && (
                <Section title={t('monitors.form.request')} description={t('monitors.form.requestHint')}>
                    <div className="grid gap-2">
                        <Label>{t('monitors.form.method')}</Label>
                        <div>
                            <Segmented<HttpMethod>
                                label={t('monitors.form.method')}
                                value={data.method}
                                options={methods}
                                onChange={(value) => form.setData('method', value)}
                            />
                        </div>
                        {errors.method && <p className="text-sm text-destructive">{errors.method}</p>}
                    </div>

                    <div className="grid gap-2">
                        <Label>{t('monitors.form.headers')}</Label>
                        {headers.map((header, index) => (
                            <div key={index} className="grid grid-cols-[1fr_1fr_auto] gap-2">
                                <Input
                                    aria-label={t('monitors.form.headerName')}
                                    placeholder="X-Api-Key"
                                    value={header.name}
                                    onChange={(event) => setHeader(index, { name: event.target.value })}
                                    className="font-mono"
                                    autoComplete="off"
                                />
                                <Input
                                    aria-label={t('monitors.form.headerValue')}
                                    value={header.value ?? ''}
                                    onChange={(event) => setHeader(index, { value: event.target.value })}
                                    className="font-mono"
                                    autoComplete="off"
                                />
                                <WithTooltip label={t('monitors.form.removeHeader')}>
                                    <Button
                                        type="button"
                                        variant="ghost"
                                        size="icon"
                                        aria-label={t('monitors.form.removeHeader')}
                                        onClick={() =>
                                            form.setData(
                                                'headers',
                                                headers.filter((_, at) => at !== index),
                                            )
                                        }
                                    >
                                        <X />
                                    </Button>
                                </WithTooltip>
                            </div>
                        ))}
                        <div>
                            <Button
                                type="button"
                                variant="outline"
                                size="sm"
                                disabled={headers.length >= 20}
                                onClick={() => form.setData('headers', [...headers, { name: '', value: '' }])}
                            >
                                <Plus />
                                {t('monitors.form.addHeader')}
                            </Button>
                        </div>
                        {headerError && <p className="text-sm text-destructive">{headerError}</p>}
                    </div>

                    {sendsBody && (
                        <TextAreaField
                            name="body"
                            label={t('monitors.form.body')}
                            hint={t('monitors.form.bodyHint')}
                            value={data.body ?? ''}
                            error={errors.body}
                            onChange={(event) => form.setData('body', event.target.value)}
                            className="font-mono"
                            spellCheck={false}
                        />
                    )}

                    <div className="grid gap-2">
                        <Label>{t('monitors.form.auth')}</Label>
                        <div>
                            <Segmented<AuthChoice>
                                label={t('monitors.form.auth')}
                                value={data.auth_type ?? 'none'}
                                options={authOptions}
                                onChange={(value) => form.setData('auth_type', value === 'none' ? null : value)}
                            />
                        </div>
                    </div>
                    {data.auth_type === 'basic' && (
                        <div className="grid gap-4 sm:grid-cols-2">
                            <Field
                                {...text('auth_username')}
                                label={t('monitors.form.authUsername')}
                                autoComplete="off"
                            />
                            <Field
                                {...text('auth_password')}
                                type="password"
                                label={t('monitors.form.authPassword')}
                                autoComplete="new-password"
                            />
                        </div>
                    )}
                    {data.auth_type === 'bearer' && (
                        <Field
                            {...text('auth_token')}
                            label={t('monitors.form.authToken')}
                            className="font-mono"
                            autoComplete="off"
                        />
                    )}

                    <div className="sm:max-w-[calc(50%-0.5rem)]">
                        <Field
                            {...number('max_redirects')}
                            label={t('monitors.form.maxRedirects')}
                            hint={t('monitors.form.maxRedirectsHint')}
                            min={0}
                            max={20}
                            placeholder="10"
                        />
                    </div>
                    <Toggle
                        id="ignore_tls_errors"
                        label={t('monitors.form.ignoreTlsErrors')}
                        hint={t('monitors.form.ignoreTlsErrorsHint')}
                        checked={data.ignore_tls_errors === true}
                        onChange={(checked) => form.setData('ignore_tls_errors', checked)}
                    />
                </Section>
            )}

            {data.kind === 'http' && (
                <Section title={t('monitors.form.assertions')} description={t('monitors.form.assertionsHint')}>
                    <div className="grid gap-4 sm:grid-cols-2">
                        <Field
                            {...text('accepted_statuses')}
                            label={t('monitors.form.acceptedStatuses')}
                            hint={t('monitors.form.acceptedStatusesHint')}
                            placeholder="200-299"
                            className="font-mono"
                        />
                        <div className="grid content-start gap-3">
                            <Field
                                {...text('keyword')}
                                label={t('monitors.form.keyword')}
                                hint={t('monitors.form.keywordHint')}
                            />
                            <Toggle
                                id="keyword_absent"
                                label={t('monitors.form.keywordAbsent')}
                                checked={data.keyword_absent === true}
                                onChange={(checked) => form.setData('keyword_absent', checked)}
                            />
                        </div>
                    </div>
                    <div className="sm:max-w-[calc(50%-0.5rem)]">
                        <Field
                            {...text('json_path')}
                            label={t('monitors.form.jsonPath')}
                            hint={t('monitors.form.jsonPathHint')}
                            className="font-mono"
                        />
                    </div>
                    <div className="grid gap-2">
                        <Label>{t('monitors.form.jsonOperator')}</Label>
                        <div>
                            <Segmented<JsonOperator>
                                label={t('monitors.form.jsonOperator')}
                                value={data.json_operator}
                                options={jsonOperators.map((value) => ({
                                    value,
                                    label: t(`monitors.form.jsonOperators.${value}`),
                                }))}
                                onChange={(value) => form.setData('json_operator', value)}
                            />
                        </div>
                        {errors.json_operator && <p className="text-sm text-destructive">{errors.json_operator}</p>}
                    </div>
                    <div className="sm:max-w-[calc(50%-0.5rem)]">
                        <Field {...text('json_value')} label={t('monitors.form.jsonValue')} className="font-mono" />
                    </div>
                </Section>
            )}

            {isPush ? (
                <Section title={t('monitors.form.schedule')}>
                    <div className="grid gap-2">
                        <Label>{t('monitors.form.expect')}</Label>
                        <div>
                            <Segmented<'interval' | 'cron'>
                                label={t('monitors.form.expect')}
                                value={isScheduled ? 'cron' : 'interval'}
                                options={[
                                    { value: 'interval', label: t('monitors.form.expectInterval') },
                                    { value: 'cron', label: t('monitors.form.expectCron') },
                                ]}
                                onChange={(value) => setIsScheduled(value === 'cron')}
                            />
                        </div>
                    </div>
                    {isScheduled && (
                        <CronFields
                            expression={data.cron_expression ?? ''}
                            timezone={data.cron_timezone ?? ''}
                            errors={{ expression: errors.cron_expression, timezone: errors.cron_timezone }}
                            onChange={({ expression = data.cron_expression, timezone = data.cron_timezone }) =>
                                form.setData({ ...data, cron_expression: expression, cron_timezone: timezone })
                            }
                        />
                    )}
                    <div className="grid gap-4 sm:grid-cols-2">
                        {!isScheduled && (
                            <DurationField
                                name="interval_seconds"
                                label={t('monitors.form.pushInterval')}
                                hint={t('monitors.form.pushIntervalHint')}
                                error={errors.interval_seconds}
                                value={data.interval_seconds}
                                units={['minute', 'hour', 'day']}
                                onChange={(value) => form.setData('interval_seconds', value)}
                            />
                        )}
                        <DurationField
                            name="grace_seconds"
                            label={t('monitors.form.grace')}
                            hint={t('monitors.form.graceHint')}
                            error={errors.grace_seconds}
                            value={data.grace_seconds ?? ''}
                            units={['minute', 'hour']}
                            onChange={(value) => form.setData('grace_seconds', value)}
                        />
                    </div>
                    <div className="sm:max-w-[calc(50%-0.5rem)]">
                        <Suffixed suffix={t('monitors.form.failuresInARow')}>
                            <Field
                                {...number('alert_after')}
                                label={t('monitors.form.alertAfter')}
                                hint={t('monitors.form.alertAfterHint')}
                                min={1}
                                max={11}
                            />
                        </Suffixed>
                    </div>
                    <details open={monitor.max_run_seconds ? true : undefined}>
                        <summary className="cursor-pointer text-sm font-medium">{t('monitors.form.running')}</summary>
                        <div className="mt-4 sm:max-w-[calc(50%-0.5rem)]">
                            <DurationField
                                name="max_run_seconds"
                                label={t('monitors.form.maxRun')}
                                hint={t('monitors.form.maxRunHint')}
                                error={errors.max_run_seconds}
                                value={data.max_run_seconds ?? ''}
                                units={['minute', 'hour', 'day']}
                                onChange={(value) => form.setData('max_run_seconds', value)}
                            />
                        </div>
                    </details>
                </Section>
            ) : (
                <Section title={t('monitors.form.schedule')}>
                    <div className="grid gap-4 sm:grid-cols-2">
                        <Suffixed suffix={t('monitors.form.seconds')}>
                            <Field {...number('interval_seconds')} label={t('monitors.form.interval')} min={20} />
                        </Suffixed>
                        <Suffixed suffix={t('monitors.form.seconds')}>
                            <Field {...number('timeout_seconds')} label={t('monitors.form.timeout')} min={1} />
                        </Suffixed>
                    </div>
                    <div className="grid gap-4 sm:grid-cols-2">
                        <Field
                            {...number('retries')}
                            label={t('monitors.form.retries')}
                            hint={t('monitors.form.retriesHint')}
                            min={0}
                        />
                        <Suffixed suffix={t('monitors.form.seconds')}>
                            <Field
                                {...number('retry_interval_seconds')}
                                label={t('monitors.form.retryInterval')}
                                hint={t('monitors.form.retryIntervalHint')}
                                min={10}
                            />
                        </Suffixed>
                    </div>
                    <div className="sm:max-w-[calc(50%-0.5rem)]">
                        <Suffixed suffix={t('monitors.form.milliseconds')}>
                            <Field
                                {...number('degraded_after_ms')}
                                label={t('monitors.form.degradedAfter')}
                                hint={t('monitors.form.degradedAfterHint')}
                                min={1}
                            />
                        </Suffixed>
                    </div>
                    <Toggle
                        id="inverted"
                        label={t('monitors.form.inverted')}
                        hint={t('monitors.form.invertedHint')}
                        checked={data.inverted === true}
                        onChange={(checked) => form.setData('inverted', checked)}
                    />
                </Section>
            )}

            <Section title={t('monitors.alerts.title')} description={t('monitors.alerts.description')}>
                <div className="sm:max-w-[calc(50%-0.5rem)]">
                    <Suffixed suffix={t('monitors.form.minutes')}>
                        <Field
                            {...number('reminder_minutes')}
                            label={t('monitors.form.reminder')}
                            hint={t('monitors.form.reminderHint')}
                            min={1}
                        />
                    </Suffixed>
                </div>
                {data.kind === 'http' && (
                    <div className="sm:max-w-[calc(50%-0.5rem)]">
                        <Suffixed suffix={t('monitors.form.days')}>
                            <Field
                                {...number('certificate_warning_days')}
                                label={t('monitors.form.certificateWarning')}
                                hint={t('monitors.form.certificateWarningHint')}
                                min={1}
                                max={365}
                            />
                        </Suffixed>
                    </div>
                )}
                <AlertChannelPicker
                    channels={channels}
                    all={data.alert_all_channels}
                    selected={data.notification_channel_ids}
                    onChange={(all, selected) =>
                        form.setData({ ...data, alert_all_channels: all, notification_channel_ids: selected })
                    }
                />
            </Section>

            <div className="flex items-center justify-end gap-2">
                <Button variant="ghost" asChild>
                    <Link href="/monitors">{t('monitors.cancel')}</Link>
                </Button>
                <Button type="submit" disabled={form.processing}>
                    {submitLabel}
                </Button>
            </div>
        </form>
    );
}

function Suffixed({ suffix, children }: { suffix: string; children: ReactNode }) {
    return (
        <div className="suffixed relative">
            {children}
            <span className="pointer-events-none absolute top-[2.05rem] right-3 text-sm text-subtle">{suffix}</span>
        </div>
    );
}

function Toggle({
    id,
    label,
    hint,
    checked,
    onChange,
}: {
    id: string;
    label: string;
    hint?: string;
    checked: boolean;
    onChange: (checked: boolean) => void;
}) {
    return (
        <div className="flex items-start gap-2">
            <Checkbox
                id={id}
                checked={checked}
                onCheckedChange={(value) => onChange(value === true)}
                className="mt-0.5"
            />
            <div className="grid gap-1">
                <Label htmlFor={id} className="font-normal">
                    {label}
                </Label>
                {hint && <p className="text-sm text-muted-foreground">{hint}</p>}
            </div>
        </div>
    );
}

function withoutNulls(monitor: MonitorFormData): MonitorFormData {
    return Object.fromEntries(Object.entries(monitor).filter(([, value]) => value !== null)) as MonitorFormData;
}
