import { usePage } from '@inertiajs/react';
import type { ReactNode } from 'react';

import { RuleForm } from '@/components/automations/rule-form';
import { AppLayout } from '@/layouts/app-layout';
import { FormPage } from '@/layouts/form-page';
import { t } from '@/lib/i18n';
import type { RuleProps } from '@/types/automations';

export default function Create({ rule, options }: RuleProps) {
    const { url } = usePage();
    // The overview links here with the monitors nobody hears about, so the rule starts out covering them.
    const monitors = new URLSearchParams(url.split('?')[1] ?? '').get('monitors')?.split(',').filter(Boolean) ?? [];
    const initial =
        monitors.length > 0
            ? {
                  ...rule,
                  name: rule.name || t('automations.rule.silentName'),
                  scope: { kind: 'monitor' as const, ids: monitors },
              }
            : rule;

    return (
        <FormPage
            title={t('automations.rule.createTitle')}
            back={{ href: '/automations', label: t('automations.back') }}
        >
            <p className="-mt-4 mb-6 text-sm text-muted-foreground">{t('automations.rule.description')}</p>
            <RuleForm automationId={null} rule={initial} options={options} />
        </FormPage>
    );
}

Create.layout = (page: ReactNode) => <AppLayout>{page}</AppLayout>;
