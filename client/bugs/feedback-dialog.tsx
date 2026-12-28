import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import styled from 'styled-components'
import { MAX_FEEDBACK_LENGTH } from '../../common/bugs'
import { CommonDialogProps } from '../dialogs/common-dialog-props'
import { FilledButton, TextButton } from '../material/button'
import { Dialog } from '../material/dialog'
import { TextField } from '../material/text-field'
import { useAppDispatch } from '../redux-hooks'
import { useSnackbarController } from '../snackbars/snackbar-overlay'
import { bodyMedium } from '../styles/typography'
import { sendFeedback } from './action-creators'

const StyledDialog = styled(Dialog)`
  max-width: 600px;
`

const Layout = styled.div`
  display: flex;
  flex-direction: column;
  gap: 16px;
`

const Description = styled.div`
  ${bodyMedium};
  color: var(--theme-on-surface-variant);
`

const ErrorText = styled.div`
  ${bodyMedium};
  color: var(--theme-error);
`

export function FeedbackDialog({ onCancel, close }: CommonDialogProps) {
  const { t } = useTranslation()
  const dispatch = useAppDispatch()
  const snackbar = useSnackbarController()
  const [message, setMessage] = useState('')
  const [sending, setSending] = useState(false)
  const [failed, setFailed] = useState(false)
  const canSend = !sending && !!message.trim() && message.length <= MAX_FEEDBACK_LENGTH

  function submit() {
    if (!canSend) {
      return
    }
    setSending(true)
    setFailed(false)
    dispatch(
      sendFeedback(message, {
        onSuccess: () => {
          close()
          snackbar.showSnackbar(t('feedback.sent', 'Thanks for your feedback!'))
        },
        onError: () => {
          setSending(false)
          setFailed(true)
        },
      }),
    )
  }

  const buttons = [
    <TextButton
      key='cancel'
      label={t('common.actions.cancel', 'Cancel')}
      onClick={onCancel}
      disabled={sending}
    />,
    <FilledButton
      key='send'
      label={sending ? t('feedback.sending', 'Sending…') : t('feedback.send', 'Send feedback')}
      onClick={submit}
      disabled={!canSend}
    />,
  ]

  return (
    <StyledDialog title={t('feedback.title', 'Feedback')} buttons={buttons} onCancel={onCancel}>
      <Layout>
        <Description>
          {t(
            'feedback.privacy',
            'Your message and app version will appear on Unspire’s feedback page. Anyone with the link can read it. Leave out IP addresses and personal details.',
          )}
        </Description>
        {failed ? (
          <ErrorText role='alert'>
            {t('feedback.error', 'Couldn’t send feedback. Please try again.')}
          </ErrorText>
        ) : null}
        <TextField
          multiline={true}
          floatingLabel={true}
          allowErrors={false}
          rows={4}
          maxRows={8}
          inputProps={{ autoFocus: true, maxLength: MAX_FEEDBACK_LENGTH }}
          maxLength={MAX_FEEDBACK_LENGTH}
          label={t('feedback.prompt', 'What could we improve in Unspire?')}
          value={message}
          onChange={e => setMessage(e.target.value)}
          disabled={sending}
        />
      </Layout>
    </StyledDialog>
  )
}
