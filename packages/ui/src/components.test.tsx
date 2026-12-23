// @vitest-environment jsdom
import { describe, expect, it } from 'vitest';
import { fireEvent, render, screen } from '@testing-library/react';
import { Button, PasswordField, Progress, Segmented, StatusPill } from './components';

describe('ui components', () => {
  it('Button maps variant and size to demo classes', () => {
    render(
      <Button variant="primary" size="sm">
        Go
      </Button>,
    );
    expect(screen.getByRole('button', { name: 'Go' }).className).toBe('btn primary sm');
  });

  it('PasswordField toggles visibility', () => {
    render(<PasswordField placeholder="tok" />);
    const input = screen.getByPlaceholderText('tok') as HTMLInputElement;
    expect(input.type).toBe('password');
    fireEvent.click(screen.getByRole('button', { name: 'Show' }));
    expect(input.type).toBe('text');
  });

  it('Progress clamps value', () => {
    render(<Progress value={2} label="p" />);
    expect(screen.getByRole('progressbar').getAttribute('aria-valuenow')).toBe('100');
  });

  it('Segmented reports selection', () => {
    let v = 'a';
    render(
      <Segmented
        options={[
          { value: 'a', label: 'A' },
          { value: 'b', label: 'B' },
        ]}
        value="a"
        onChange={(n) => (v = n)}
      />,
    );
    fireEvent.click(screen.getByRole('radio', { name: 'B' }));
    expect(v).toBe('b');
  });

  it('StatusPill shows English labels by default', () => {
    render(<StatusPill state="off" />);
    expect(screen.getByText('Not connected')).toBeTruthy();
  });

  it('StatusPill follows <html lang="th">', () => {
    document.documentElement.lang = 'th';
    try {
      render(<StatusPill state="on" />);
      expect(screen.getByText('● เชื่อมต่อแล้ว')).toBeTruthy();
    } finally {
      document.documentElement.lang = '';
    }
  });
});
