ALTER TABLE public.currency
    ADD COLUMN minor_units INTEGER NOT NULL DEFAULT 2 CHECK (minor_units BETWEEN 0 AND 8);

UPDATE public.currency SET minor_units = 0 WHERE code IN ('CLP', 'JPY');

ALTER TABLE public.purchase_detail
    ADD COLUMN split_scale INTEGER CHECK (split_scale BETWEEN 0 AND 8);

ALTER TABLE public.purchase_detail_share
    ALTER COLUMN share_rate DROP NOT NULL,
    ADD COLUMN share_amount NUMERIC CHECK (share_amount >= 0 AND share_amount < 'Infinity'::numeric),
    ADD CHECK (num_nonnulls(share_rate, share_amount) = 1);

CREATE OR REPLACE VIEW public.purchase_total AS
SELECT p.group_id, p.id AS purchase_id,
    round(coalesce(sum(coalesce(round(d.total_price, d.split_scale), d.total_price)), 0), 8) AS total_amount
FROM public.purchase p
LEFT JOIN public.purchase_detail d ON d.group_id = p.group_id AND d.purchase_id = p.id
GROUP BY p.group_id, p.id;

CREATE OR REPLACE VIEW public.participant_balance AS
SELECT group_id, participant_id, currency, round(sum(delta), 8) AS balance
FROM (
    SELECT p.group_id, p.paid_by AS participant_id, p.currency, t.total_amount AS delta
    FROM public.purchase p
    JOIN public.purchase_total t ON t.group_id = p.group_id AND t.purchase_id = p.id

    UNION ALL

    SELECT s.group_id, s.participant_id, p.currency, -coalesce(s.share_amount, d.total_price * s.share_rate)
    FROM public.purchase_detail_share s
    JOIN public.purchase_detail d ON d.group_id = s.group_id AND d.id = s.purchase_detail_id
    JOIN public.purchase p ON p.group_id = d.group_id AND p.id = d.purchase_id

    UNION ALL

    SELECT group_id, from_participant_id, currency, amount FROM public.payment

    UNION ALL

    SELECT group_id, to_participant_id, currency, -amount FROM public.payment
) AS entries
GROUP BY group_id, participant_id, currency;
