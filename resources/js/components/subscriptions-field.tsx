import { Link } from '@inertiajs/react';

import { Segmented } from '@/components/segmented';
import { Label } from '@/components/ui/label';
import { Switch } from '@/components/ui/switch';
import { t } from '@/lib/i18n';

interface Props {
    enabled: boolean;
    outageMails: boolean;
    mailConfigured: boolean;
    error?: string;
    onEnabledChange: (enabled: boolean) => void;
    onOutageMailsChange: (outageMails: boolean) => void;
}

const modes = (['team', 'outages'] as const).map((value) => ({
    value,
    label: t(`statusPages.subscriptions.modes.${value}`),
}));

/** Whether visitors can leave an address, and whether they hear of outages without anyone sending it. */
export function SubscriptionsField({
    enabled,
    outageMails,
    mailConfigured,
    error,
    onEnabledChange,
    onOutageMailsChange,
}: Props) {
    const mode = outageMails ? 'outages' : 'team';

    return (
        <div className="grid gap-5">
            <div className="flex items-start gap-3">
                <Switch
                    id="subscriptions_enabled"
                    checked={enabled}
                    // What is on can always be turned off...
                    disabled={!mailConfigured && !enabled}
                    onCheckedChange={onEnabledChange}
                    className="mt-0.5"
                />
                <div className="grid gap-1">
                    <Label htmlFor="subscriptions_enabled">{t('statusPages.subscriptions.enabled')}</Label>
                    <p className="text-sm text-muted-foreground">{t('statusPages.subscriptions.enabledHint')}</p>
                    {!mailConfigured && (
                        <p className="text-sm text-status-degraded">
                            {t('statusPages.subscriptions.noMail')}{' '}
                            <Link href="/settings/mail" className="underline underline-offset-4">
                                {t('statusPages.subscriptions.mailSettings')}
                            </Link>
                        </p>
                    )}
                    {error && <p className="text-sm text-destructive">{error}</p>}
                </div>
            </div>
            {enabled && (
                <div className="grid gap-2">
                    <Label>{t('statusPages.subscriptions.mode')}</Label>
                    <div>
                        <Segmented
                            label={t('statusPages.subscriptions.mode')}
                            value={mode}
                            options={modes}
                            onChange={(next) => onOutageMailsChange(next === 'outages')}
                        />
                    </div>
                    <p className="text-sm text-muted-foreground">{t(`statusPages.subscriptions.modeHints.${mode}`)}</p>
                </div>
            )}
        </div>
    );
}
