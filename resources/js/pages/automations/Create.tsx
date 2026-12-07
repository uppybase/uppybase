import { Head, Link, useForm } from '@inertiajs/react';
import { ArrowRight, ChevronLeft, LoaderCircle, SquareDashed, Zap } from 'lucide-react';
import { useState, type FormEvent, type ReactNode } from 'react';

import { FlowPreview } from '@/components/automations/flow-preview';
import { Field } from '@/components/field';
import { Button } from '@/components/ui/button';
import { AppLayout } from '@/layouts/app-layout';
import { t } from '@/lib/i18n';
import { cn } from '@/lib/utils';
import type { CreateProps, TemplateKey } from '@/types/automations';

export default function Create({ templates, catalog }: CreateProps) {
    const gallery = templates.filter((template) => template.key !== 'blank');
    const first = gallery[0]?.key ?? 'blank';
    const form = useForm<{ name: string; template: TemplateKey }>({
        name: first === 'blank' ? '' : t(`automations.templates.${first}.title`),
        template: first,
    });
    const [named, setNamed] = useState(false);

    function choose(template: TemplateKey) {
        form.setData((data) => ({
            template,
            name: named ? data.name : template === 'blank' ? '' : t(`automations.templates.${template}.title`),
        }));
    }

    function submit(event: FormEvent) {
        event.preventDefault();
        form.post('/automations');
    }

    return (
        <form onSubmit={submit} className="mx-auto max-w-4xl">
            <Head title={t('automations.create.title')} />
            <Link
                href="/automations"
                className="inline-flex items-center gap-1 text-sm text-muted-foreground transition-colors hover:text-foreground"
            >
                <ChevronLeft className="size-4" /> {t('automations.back')}
            </Link>
            <h1 className="mt-2 text-2xl font-semibold tracking-tight">{t('automations.create.title')}</h1>
            <p className="mt-1 text-sm text-muted-foreground">{t('automations.create.description')}</p>

            <Link
                href="/automations/rules/create"
                className="group mt-6 flex items-center gap-4 rounded-xl border bg-card p-5 transition-colors outline-none hover:border-brand focus-visible:ring-[3px] focus-visible:ring-ring/50"
            >
                <span className="flex size-10 shrink-0 items-center justify-center rounded-full bg-brand-soft text-brand">
                    <Zap className="size-5" />
                </span>
                <span className="grid flex-1 gap-0.5">
                    <span className="font-medium">{t('automations.create.rule')}</span>
                    <span className="text-sm text-muted-foreground">{t('automations.create.ruleDescription')}</span>
                </span>
                <ArrowRight className="size-4 text-muted-foreground transition-transform group-hover:translate-x-0.5 group-hover:text-brand" />
            </Link>

            <div className="mt-8 flex items-baseline justify-between gap-4">
                <h2 className="text-sm font-semibold">{t('automations.create.canvas')}</h2>
                <span className="text-xs text-muted-foreground">{t('automations.create.canvasHint')}</span>
            </div>

            <div
                role="radiogroup"
                aria-label={t('automations.create.canvas')}
                className="mt-3 grid gap-3 sm:grid-cols-2 lg:grid-cols-3"
            >
                {gallery.map((template) => (
                    <TemplateCard
                        key={template.key}
                        checked={form.data.template === template.key}
                        onSelect={() => choose(template.key)}
                        title={t(`automations.templates.${template.key}.title`)}
                        description={t(`automations.templates.${template.key}.description`)}
                    >
                        <FlowPreview graph={template.graph} catalog={catalog} />
                    </TemplateCard>
                ))}
                <TemplateCard
                    checked={form.data.template === 'blank'}
                    onSelect={() => choose('blank')}
                    title={t('automations.templates.blank.title')}
                    description={t('automations.templates.blank.description')}
                >
                    <div className="flex h-full items-center justify-center text-subtle">
                        <SquareDashed className="size-8" strokeWidth={1.25} />
                    </div>
                </TemplateCard>
            </div>

            <div className="sticky bottom-0 mt-6 -mx-4 flex flex-wrap items-end gap-4 border-t bg-background/90 px-4 py-4 backdrop-blur sm:mx-0 sm:rounded-xl sm:border sm:bg-card sm:p-5">
                <div className="min-w-60 flex-1">
                    <Field
                        name="name"
                        label={t('automations.create.name')}
                        value={form.data.name}
                        error={form.errors.name}
                        placeholder={t('automations.create.namePlaceholder')}
                        onChange={(event) => {
                            setNamed(event.target.value !== '');
                            form.setData('name', event.target.value);
                        }}
                    />
                </div>
                <Button type="submit" disabled={form.processing || form.data.name.trim() === ''}>
                    {form.processing && <LoaderCircle className="animate-spin" />}
                    {t('automations.create.submit')}
                </Button>
            </div>
            {form.errors.template && <p className="mt-2 text-sm text-destructive">{form.errors.template}</p>}
        </form>
    );
}

Create.layout = (page: ReactNode) => <AppLayout>{page}</AppLayout>;

function TemplateCard({
    checked,
    onSelect,
    title,
    description,
    children,
}: {
    checked: boolean;
    onSelect: () => void;
    title: string;
    description: string;
    children: ReactNode;
}) {
    return (
        <button
            type="button"
            role="radio"
            aria-checked={checked}
            onClick={onSelect}
            className={cn(
                'group flex flex-col overflow-hidden rounded-xl border bg-card text-left transition-[border-color,box-shadow] outline-none hover:border-border-strong focus-visible:ring-[3px] focus-visible:ring-ring/50',
                checked && 'border-brand ring-2 ring-brand/25 hover:border-brand',
            )}
        >
            <div
                className="h-32 border-b bg-background [background-image:radial-gradient(var(--border)_1px,transparent_1px)] [background-size:14px_14px]"
                aria-hidden
            >
                {children}
            </div>
            <div className="grid gap-1 p-4">
                <span className="flex items-center gap-2 text-sm font-medium">
                    <span
                        className={cn(
                            'flex size-4 shrink-0 items-center justify-center rounded-full border border-input',
                            checked && 'border-brand',
                        )}
                    >
                        {checked && <span className="size-2 rounded-full bg-brand" />}
                    </span>
                    {title}
                </span>
                <span className="text-sm text-muted-foreground">{description}</span>
            </div>
        </button>
    );
}
