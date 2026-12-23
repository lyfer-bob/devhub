import { useMutation } from '@tanstack/react-query';
import { t } from '@devhub/shared';
import { Button } from '@devhub/ui';
import { api } from '../../lib/api';
import { toast } from '../../stores/toast';
import { errMsg } from '../claude/util';
import { setTelegramState, spacedCode, useTelegram } from './queries';
import './telegram.css';

/** Step 2 of connecting the bot: the code the user sends to the bot from their own Telegram. */
export function PairingCode() {
  const { data: s } = useTelegram();
  const renew = useMutation({
    mutationFn: api.telegram.newCode,
    onSuccess: setTelegramState,
    onError: (e) => toast(errMsg(e), 'bad'),
  });
  if (!s) return null;
  if (s.error) return <div className="hint tg-err">{s.error}</div>;
  const bot = s.bot ?? t('your bot', 'bot ของคุณ');
  if (!s.pairing)
    return (
      <>
        <div className="hint">{t('The pairing code has expired', 'รหัสจับคู่หมดอายุแล้ว')}</div>
        <Button size="sm" style={{ alignSelf: 'flex-start' }} onClick={() => renew.mutate()}>
          {t('Get a new code', 'ขอรหัสใหม่')}
        </Button>
      </>
    );
  return (
    <>
      <div className="hint">
        {t('Step 2 · send this code to ', 'ขั้นที่ 2 · ส่งรหัสนี้ให้ ')}
        <b>{bot}</b>
        {t(' in Telegram to confirm it is you', ' ใน Telegram เพื่อยืนยันว่าเป็นคุณ')}
      </div>
      <div className="devcode" data-testid="tg-code" aria-label={t('Pairing code', 'รหัสจับคู่')}>
        {spacedCode(s.pairing.code)}
      </div>
      <div className="wait">
        <span className="spin2" />
        {t('Waiting for your message… (expires in 10 minutes)', 'รอข้อความจากคุณ… (หมดอายุใน 10 นาที)')}
      </div>
    </>
  );
}
