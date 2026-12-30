-- Preserve custom channel names and leave an existing PsiLink channel alone.
UPDATE channels
SET name = 'PsiLink'
WHERE id = 1
  AND name = 'Unspire'
  AND NOT EXISTS (SELECT 1 FROM channels WHERE lower(name) = 'psilink');
