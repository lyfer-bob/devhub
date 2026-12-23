import { ATTACH_LIMITS, t } from '@devhub/shared';
import { api } from '../../lib/api';
import { toast } from '../../stores/toast';
import { NO_DRAFT, useClaude } from './store';
import { errMsg } from './util';

/** Claude scales bigger pictures down anyway; doing it here keeps messages small. */
const MAX_EDGE = 2000;
const MAX_IMAGE = 3_500_000;
const CLAUDE_READS = /^image\/(png|jpeg|gif|webp)$/;

/**
 * Files in a paste. Office apps put a picture of the copied text next to the text itself:
 * then the text is what was meant.
 */
export function filesOf(data: DataTransfer): File[] {
  const files = [...data.files];
  const richText = data.types.includes('text/html') && data.types.includes('text/plain');
  return richText ? [] : files;
}

/** Big pictures, and kinds Claude cannot see (HEIC, TIFF, BMP), become a PNG or JPEG. */
async function prepare(file: File): Promise<File> {
  if (!file.type.startsWith('image/')) return file;
  const bmp = await createImageBitmap(file).catch(() => null);
  if (!bmp) return file;
  try {
    const scale = Math.min(1, MAX_EDGE / Math.max(bmp.width, bmp.height));
    if (scale === 1 && file.size <= MAX_IMAGE && CLAUDE_READS.test(file.type)) return file;
    const canvas = document.createElement('canvas');
    canvas.width = Math.max(1, Math.round(bmp.width * scale));
    canvas.height = Math.max(1, Math.round(bmp.height * scale));
    canvas.getContext('2d')?.drawImage(bmp, 0, 0, canvas.width, canvas.height);
    const encode = (type: string) =>
      new Promise<Blob | null>((done) => canvas.toBlob(done, type, 0.9));
    let out = await encode('image/png');
    if (!out || out.size > MAX_IMAGE) out = await encode('image/jpeg');
    if (!out) return file;
    const ext = out.type === 'image/png' ? 'png' : 'jpg';
    return new File([out], `${file.name.replace(/\.[^.]*$/, '') || 'image'}.${ext}`, {
      type: out.type,
    });
  } finally {
    bmp.close();
  }
}

const toBase64 = (file: File) =>
  new Promise<string>((resolve, reject) => {
    const r = new FileReader();
    r.onload = () => resolve(String(r.result).split(',')[1] ?? '');
    // A folder ends up here too.
    r.onerror = () => reject(new Error(t(`Cannot read ${file.name}`, `อ่าน ${file.name} ไม่ได้`)));
    r.readAsDataURL(file);
  });

/** Adds files to a draft, in order. Problems are reported per file; the rest still go in. */
export async function addFiles(list: File[], draftId: string): Promise<void> {
  const { setDraft } = useClaude.getState();
  for (const f of list) {
    try {
      const have = (useClaude.getState().drafts[draftId] ?? NO_DRAFT).files.length;
      if (have >= ATTACH_LIMITS.files) {
        toast(t('Up to 10 files per message', 'แนบได้ไม่เกิน 10 ไฟล์ต่อข้อความ'), 'warn');
        return;
      }
      const file = await prepare(f);
      if (file.size > ATTACH_LIMITS.bytes)
        throw new Error(t(`${f.name} is over 20 MB`, `${f.name} ใหญ่เกิน 20 MB`));
      const saved = await api.claude.attach(file.name, await toBase64(file));
      setDraft(draftId, (d) => ({ ...d, files: [...d.files, saved] }));
    } catch (e) {
      toast(errMsg(e), 'bad');
    }
  }
}
