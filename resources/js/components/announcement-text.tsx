import { levelOptions } from '@/components/announcements';
import { Field } from '@/components/field';
import { Segmented } from '@/components/segmented';
import { TextAreaField } from '@/components/text-area-field';
import { Checkbox } from '@/components/ui/checkbox';
import { Label } from '@/components/ui/label';
import { t } from '@/lib/i18n';
import type { AnnouncementLevel } from '@/types';

export interface AnnouncementWords {
    title: string;
    body: string;
    level: AnnouncementLevel;
}

/** What an announcement on several pages says. */
export function AnnouncementText({
    value,
    errors,
    onChange,
}: {
    value: AnnouncementWords;
    errors: Record<string, string | undefined>;
    onChange: (change: Partial<AnnouncementWords>) => void;
}) {
    return (
        <>
            <Field
                name="title"
                label={t('statusPages.announcements.titleLabel')}
                placeholder={t('statusPages.announcements.titlePlaceholder')}
                value={value.title}
                error={errors.title}
                onChange={(event) => onChange({ title: event.target.value })}
            />
            <TextAreaField
                name="body"
                label={t('statusPages.announcements.body')}
                hint={t('statusPages.announcements.bodyHint')}
                value={value.body}
                error={errors.body}
                rows={4}
                onChange={(event) => onChange({ body: event.target.value })}
            />
            <div className="grid justify-items-start gap-2">
                <Label>{t('statusPages.announcements.level')}</Label>
                <Segmented<AnnouncementLevel>
                    label={t('statusPages.announcements.level')}
                    value={value.level}
                    options={levelOptions}
                    onChange={(level) => onChange({ level })}
                />
            </div>
        </>
    );
}

/** Something extra to do, off until someone ticks it. */
export function Extra({
    label,
    hint,
    checked,
    onChange,
}: {
    label: string;
    hint?: string;
    checked: boolean;
    onChange: (checked: boolean) => void;
}) {
    return (
        <label className="flex cursor-pointer items-start gap-3">
            <Checkbox className="mt-0.5" checked={checked} onCheckedChange={(next) => onChange(next === true)} />
            <span className="grid gap-0.5">
                <span className="text-sm font-medium">{label}</span>
                {hint && <span className="text-xs text-muted-foreground">{hint}</span>}
            </span>
        </label>
    );
}

/** How many emails go out, and that some people get several. */
export function emailsHint(emails: number, people = emails): string {
    if (people < emails) {
        return t('statusPages.shared.notify.people', { count: emails, people });
    }

    return t(emails === 1 ? 'statusPages.shared.notify.one' : 'statusPages.shared.notify.other', { count: emails });
}
