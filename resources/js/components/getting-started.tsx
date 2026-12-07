import { Link, router } from '@inertiajs/react';
import { ChevronRight, Circle, CircleCheck } from 'lucide-react';

import { Button } from '@/components/ui/button';
import { t } from '@/lib/i18n';
import { cn } from '@/lib/utils';

/** Which of the first things to do with a new installation are done. */
export interface Onboarding {
    monitor: boolean;
    channel: boolean;
    mail: boolean;
    backups: boolean;
}

const onboardingSteps = [
    { key: 'monitor', href: '/monitors/create' },
    { key: 'channel', href: '/notifications/create' },
    { key: 'mail', href: '/settings/mail' },
    { key: 'backups', href: '/settings/backups' },
] as const;

export function GettingStarted({ onboarding }: { onboarding: Onboarding }) {
    const done = onboardingSteps.filter((step) => onboarding[step.key]).length;

    return (
        <section aria-labelledby="getting-started" className="mt-6 rounded-xl border bg-card">
            <div className="flex items-start justify-between gap-4 px-5 py-4">
                <div className="grid gap-1">
                    <h2 id="getting-started" className="text-sm font-semibold">
                        {t('onboarding.title')}
                    </h2>
                    <p className="text-sm text-muted-foreground">
                        {t('onboarding.progress', { done: String(done), total: String(onboardingSteps.length) })}
                    </p>
                </div>
                <Button
                    variant="ghost"
                    size="sm"
                    onClick={() => router.post('/onboarding/dismissal', {}, { preserveScroll: true })}
                >
                    {t('onboarding.dismiss')}
                </Button>
            </div>
            <ul className="divide-y border-t">
                {onboardingSteps.map(({ key, href }) => (
                    <li key={key}>
                        <Link
                            href={href}
                            className="flex items-center gap-3 px-5 py-3 text-sm transition-colors hover:bg-muted/50"
                        >
                            {onboarding[key] ? (
                                <CircleCheck className="size-4 shrink-0 text-status-up" aria-hidden="true" />
                            ) : (
                                <Circle className="size-4 shrink-0 text-subtle" aria-hidden="true" />
                            )}
                            <span className="grid flex-1 gap-0.5">
                                <span className={cn('font-medium', onboarding[key] && 'text-muted-foreground')}>
                                    {t(`onboarding.steps.${key}.title`)}
                                    {onboarding[key] && <span className="sr-only"> ({t('onboarding.done')})</span>}
                                </span>
                                <span className="text-muted-foreground">
                                    {t(`onboarding.steps.${key}.description`)}
                                </span>
                            </span>
                            <ChevronRight className="size-4 shrink-0 text-subtle" aria-hidden="true" />
                        </Link>
                    </li>
                ))}
            </ul>
        </section>
    );
}
