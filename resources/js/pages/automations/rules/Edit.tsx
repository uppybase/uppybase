import type { ReactNode } from 'react';

import { RuleForm } from '@/components/automations/rule-form';
import { AppLayout } from '@/layouts/app-layout';
import { FormPage } from '@/layouts/form-page';
import { t } from '@/lib/i18n';
import type { RuleProps } from '@/types/automations';

export default function Edit({ automation, rule, options }: RuleProps) {
    return (
        <FormPage title={t('automations.rule.editTitle')} back={{ href: '/automations', label: t('automations.back') }}>
            <RuleForm key={automation?.id} automationId={automation?.id ?? null} rule={rule} options={options} />
        </FormPage>
    );
}

Edit.layout = (page: ReactNode) => <AppLayout>{page}</AppLayout>;
