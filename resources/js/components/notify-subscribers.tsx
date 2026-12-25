import { Checkbox } from '@/components/ui/checkbox';
import { t } from '@/lib/i18n';

/** Sends what is being written to the people who subscribed to the status page. Off until someone ticks it. */
export function NotifySubscribers({
    count,
    checked,
    onChange,
}: {
    /** How many people get the email. */
    count: number;
    checked: boolean;
    onChange: (checked: boolean) => void;
}) {
    return (
        <label className="flex cursor-pointer items-start gap-3">
            <Checkbox className="mt-0.5" checked={checked} onCheckedChange={(next) => onChange(next === true)} />
            <span className="grid gap-0.5">
                <span className="text-sm font-medium">{t('statusPages.notify.label')}</span>
                <span className="text-xs text-muted-foreground">
                    {t(count === 1 ? 'statusPages.notify.one' : 'statusPages.notify.count', { count })}
                </span>
            </span>
        </label>
    );
}
