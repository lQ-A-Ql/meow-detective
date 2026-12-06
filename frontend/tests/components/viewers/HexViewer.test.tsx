import { fireEvent, render, screen } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { HexViewer } from '@/components/viewers/HexViewer';

beforeEach(() => {
  vi.stubGlobal(
    'ResizeObserver',
    class {
      observe = vi.fn();
      disconnect = vi.fn();
      unobserve = vi.fn();
    },
  );
});

describe('HexViewer', () => {
  it('keeps displayed and selected offsets exact above the safe integer range', () => {
    const baseOffset = 9007199254740993n;
    render(<HexViewer rawBytes={new Uint8Array([0x41, 0x42, 0x43])} baseOffset={baseOffset} />);
    const offset = baseOffset + 1n;
    fireEvent.pointerDown(screen.getByTestId(`hex-byte-${offset}`), { button: 0, pointerId: 1 });
    fireEvent.pointerUp(window, { pointerId: 1 });
    expect(screen.getByTestId(`ascii-byte-${offset}`)).toHaveAttribute('data-selected', 'true');
    fireEvent.keyDown(screen.getByTestId('hex-scroll-container'), { key: 'ArrowRight' });
    expect(screen.getByTestId(`hex-byte-${offset + 1n}`)).toHaveAttribute('data-selected', 'true');
    expect(screen.getByRole('rowheader')).toHaveTextContent('20000000000001');
  });
  it('renders hex bytes', () => {
    const rawBytes = new Uint8Array([
      0x4d, 0x5a, 0x90, 0, 3, 0, 0, 0, 4, 0, 0, 0, 0xff, 0xff, 0, 0, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0x40, 0, 0, 0, 0, 0, 0,
      0,
    ]);

    render(<HexViewer rawBytes={rawBytes} />);

    expect(screen.getByText('00000000')).toBeDefined();
    expect(screen.getByText('00000010')).toBeDefined();
    expect(screen.getByTestId('hex-byte-0')).toHaveTextContent('4D');
    expect(screen.getByTestId('hex-byte-15')).toHaveTextContent('00');
    expect(screen.getByTestId('ascii-byte-0')).toHaveTextContent('M');
  });

  it('shows empty state when no data', () => {
    render(<HexViewer rawBytes={new Uint8Array()} />);

    expect(screen.getByText('选择文件后显示十六进制预览')).toBeDefined();
  });

  it('renders when ResizeObserver is unavailable', () => {
    vi.unstubAllGlobals();

    render(<HexViewer rawBytes={new Uint8Array([0x4d, 0x5a, 0x90, 0, 3, 0, 0, 0, 4, 0, 0, 0, 0xff, 0xff, 0, 0])} />);

    expect(screen.getByText('00000000')).toBeDefined();
    expect(screen.getByTestId('hex-byte-0')).toHaveTextContent('4D');
  });

  it('renders only the visible window for large hex datasets', () => {
    const rawBytes = Uint8Array.from({ length: 16_000 }, (_, index) => 0x41 + (index % 16));

    render(<HexViewer rawBytes={rawBytes} lineHeight={20} />);

    const scrollContainer = screen.getByTestId('hex-scroll-container');
    const visibleWindow = screen.getByTestId('hex-visible-window');

    expect(visibleWindow.childElementCount).toBeLessThan(rawBytes.length / 16);
    expect(visibleWindow.textContent).toContain('00000000');
    expect(visibleWindow.textContent).not.toContain('00003E70');
    expect(visibleWindow.firstElementChild?.getAttribute('data-row-index')).toBe('0');

    fireEvent.scroll(scrollContainer, { target: { scrollTop: 19_000 } });

    expect(visibleWindow.childElementCount).toBeLessThan(rawBytes.length / 16);
    expect(visibleWindow.textContent).toContain('00003B60');
    expect(visibleWindow.textContent).not.toContain('00000000');
    expect(visibleWindow.firstElementChild?.getAttribute('data-row-index')).toBe('945');
  });

  it('requests more data when scrolling near the bottom edge', () => {
    const rawBytes = Uint8Array.from({ length: 16_000 }, (_, index) => 0x41 + (index % 16));
    const onNeedMoreRange = vi.fn();

    render(<HexViewer rawBytes={rawBytes} lineHeight={20} onNeedMoreRange={onNeedMoreRange} />);

    const scrollContainer = screen.getByTestId('hex-scroll-container');
    fireEvent.scroll(scrollContainer, {
      target: { scrollTop: 19_500 },
    });

    expect(onNeedMoreRange).toHaveBeenCalledWith('next');
  });

  it('does not request a previous range for the initial chunk', () => {
    const onNeedMoreRange = vi.fn();
    const rawBytes = Uint8Array.from({ length: 64 * 1024 }, (_, index) => index % 256);

    render(<HexViewer rawBytes={rawBytes} baseOffset={0n} fileSize={128n * 1024n} onNeedMoreRange={onNeedMoreRange} />);

    fireEvent.scroll(screen.getByTestId('hex-scroll-container'), {
      target: { scrollTop: 0 },
    });

    expect(onNeedMoreRange).not.toHaveBeenCalled();
  });

  it('requests a previous range from a later chunk', () => {
    const onNeedMoreRange = vi.fn();
    const rawBytes = Uint8Array.from({ length: 64 * 1024 }, (_, index) => index % 256);

    render(
      <HexViewer
        rawBytes={rawBytes}
        baseOffset={64n * 1024n}
        fileSize={128n * 1024n}
        onNeedMoreRange={onNeedMoreRange}
      />,
    );

    fireEvent.scroll(screen.getByTestId('hex-scroll-container'), {
      target: { scrollTop: 0 },
    });

    expect(onNeedMoreRange).toHaveBeenCalledWith('previous');
  });

  it('links Hex and ASCII highlighting by absolute byte offset', () => {
    render(<HexViewer rawBytes={new Uint8Array([0x41, 0x42, 0x00])} baseOffset={32n} fileSize={35n} />);

    const hex = screen.getByTestId('hex-byte-33');
    const ascii = screen.getByTestId('ascii-byte-33');
    fireEvent.pointerMove(hex);

    expect(hex).toHaveAttribute('data-highlighted', 'true');
    expect(ascii).toHaveAttribute('data-highlighted', 'true');
    expect(ascii).toHaveTextContent('B');

    fireEvent.pointerMove(screen.getByTestId('ascii-byte-34'));
    expect(screen.getByTestId('hex-byte-34')).toHaveAttribute('data-highlighted', 'true');
    expect(screen.getByTestId('ascii-byte-34')).toHaveTextContent('.');
    expect(hex).not.toHaveAttribute('data-highlighted');
  });

  it('locks linked highlighting on pointer selection and supports keyboard byte navigation', () => {
    render(<HexViewer rawBytes={new Uint8Array([0x41, 0x42, 0x43])} baseOffset={16n} />);

    const container = screen.getByTestId('hex-scroll-container');
    fireEvent.pointerDown(screen.getByTestId('ascii-byte-16'), { button: 0, pointerId: 1 });
    fireEvent.pointerUp(screen.getByTestId('ascii-byte-16'), { pointerId: 1 });
    fireEvent.pointerLeave(container);

    expect(screen.getByTestId('hex-byte-16')).toHaveAttribute('data-selected', 'true');
    expect(screen.getByTestId('ascii-byte-16')).toHaveAttribute('data-selected', 'true');

    fireEvent.keyDown(container, { key: 'ArrowRight' });
    expect(screen.getByTestId('hex-byte-17')).toHaveAttribute('data-selected', 'true');
    expect(screen.getByTestId('ascii-byte-17')).toHaveAttribute('data-selected', 'true');
    expect(screen.getByTestId('hex-byte-16')).not.toHaveAttribute('data-selected');
  });

  it('does not jump highlighting to the active first byte over cell gaps', () => {
    render(<HexViewer rawBytes={new Uint8Array([0x41, 0x42, 0x43])} baseOffset={64n} activeOffset={64n} />);

    const container = screen.getByTestId('hex-scroll-container');
    fireEvent.pointerMove(screen.getByTestId('hex-byte-66'));
    fireEvent.pointerMove(container);

    expect(screen.getByTestId('hex-byte-66')).toHaveAttribute('data-highlighted', 'true');
    expect(screen.getByTestId('ascii-byte-66')).toHaveAttribute('data-highlighted', 'true');
    expect(screen.getByTestId('hex-byte-64')).not.toHaveAttribute('data-highlighted');

    fireEvent.pointerLeave(container);
    expect(screen.getByTestId('hex-byte-66')).not.toHaveAttribute('data-highlighted');
    expect(screen.getByTestId('hex-byte-64')).not.toHaveAttribute('data-highlighted');
  });

  it('selects a linked Hex and ASCII byte range by plain pointer drag', () => {
    render(<HexViewer rawBytes={new Uint8Array([0x41, 0x42, 0x43, 0x44, 0x45, 0x46])} baseOffset={16n} />);

    fireEvent.pointerDown(screen.getByTestId('hex-byte-17'), { button: 0, pointerId: 2 });
    fireEvent.pointerMove(screen.getByTestId('ascii-byte-20'), { buttons: 1, pointerId: 2 });
    fireEvent.pointerUp(screen.getByTestId('ascii-byte-20'), { pointerId: 2 });

    for (const offset of [17, 18, 19, 20]) {
      expect(screen.getByTestId(`hex-byte-${offset}`)).toHaveAttribute('data-selected', 'true');
      expect(screen.getByTestId(`ascii-byte-${offset}`)).toHaveAttribute('data-selected', 'true');
    }
    expect(screen.getByTestId('hex-byte-16')).not.toHaveAttribute('data-selected');
    expect(screen.getByTestId('ascii-byte-21')).not.toHaveAttribute('data-selected');
  });

  it('ends plain pointer selection when the pointer is released outside the viewer', () => {
    render(<HexViewer rawBytes={new Uint8Array([0x41, 0x42, 0x43, 0x44])} baseOffset={32n} />);

    fireEvent.pointerDown(screen.getByTestId('hex-byte-32'), { button: 0, pointerId: 3 });
    fireEvent.pointerMove(screen.getByTestId('hex-byte-34'), { buttons: 1, pointerId: 3 });
    fireEvent.pointerUp(window, { pointerId: 3 });
    fireEvent.pointerMove(screen.getByTestId('hex-byte-35'), { buttons: 0, pointerId: 3 });

    expect(screen.getByTestId('hex-byte-34')).toHaveAttribute('data-selected', 'true');
    expect(screen.getByTestId('hex-byte-35')).not.toHaveAttribute('data-selected');
  });

  it('ends plain pointer selection when the window loses focus', () => {
    render(<HexViewer rawBytes={new Uint8Array([0x41, 0x42, 0x43, 0x44])} baseOffset={48n} />);

    fireEvent.pointerDown(screen.getByTestId('hex-byte-48'), { button: 0, pointerId: 4 });
    fireEvent.pointerMove(screen.getByTestId('hex-byte-50'), { buttons: 1, pointerId: 4 });
    fireEvent.blur(window);
    fireEvent.pointerMove(screen.getByTestId('hex-byte-51'), { buttons: 0, pointerId: 4 });

    expect(screen.getByTestId('hex-byte-50')).toHaveAttribute('data-selected', 'true');
    expect(screen.getByTestId('hex-byte-51')).not.toHaveAttribute('data-selected');
  });

  it('preserves selection when the viewport options change', () => {
    const rawBytes = new Uint8Array([0x41, 0x42, 0x43]);
    const { rerender } = render(<HexViewer rawBytes={rawBytes} baseOffset={80n} lineHeight={20} />);

    fireEvent.pointerDown(screen.getByTestId('hex-byte-81'), { button: 0, pointerId: 5 });
    fireEvent.pointerUp(window, { pointerId: 5 });
    rerender(<HexViewer rawBytes={rawBytes} baseOffset={80n} lineHeight={24} />);

    expect(screen.getByTestId('hex-byte-81')).toHaveAttribute('data-selected', 'true');
    expect(screen.getByTestId('ascii-byte-81')).toHaveAttribute('data-selected', 'true');
  });

  it('renders one continuous selection band per row instead of per-byte backgrounds', () => {
    render(<HexViewer rawBytes={new Uint8Array([0x41, 0x42, 0x43, 0x44, 0x45])} baseOffset={16n} />);

    fireEvent.pointerDown(screen.getByTestId('hex-byte-17'), { button: 0, pointerId: 6 });
    fireEvent.pointerMove(screen.getByTestId('ascii-byte-19'), { buttons: 1, pointerId: 6 });
    fireEvent.pointerUp(window, { pointerId: 6 });

    const hexBands = screen.getAllByTestId('hex-selection-band');
    const asciiBands = screen.getAllByTestId('ascii-selection-band');
    expect(hexBands).toHaveLength(1);
    expect(asciiBands).toHaveLength(1);
    expect(hexBands[0].style.left).toBe('3ch');
    expect(hexBands[0].style.width).toBe('8ch');
    expect(asciiBands[0].style.left).toBe('1ch');
    expect(asciiBands[0].style.width).toBe('3ch');
    expect(screen.getByTestId('hex-byte-17').className).not.toContain('--forensics-selection-bg');
  });

  it('splits a selection band across the byte-8 group gap', () => {
    render(<HexViewer rawBytes={Uint8Array.from({ length: 16 }, (_, index) => index)} baseOffset={0n} />);

    fireEvent.pointerDown(screen.getByTestId('hex-byte-6'), { button: 0, pointerId: 7 });
    fireEvent.pointerMove(screen.getByTestId('ascii-byte-9'), { buttons: 1, pointerId: 7 });
    fireEvent.pointerUp(window, { pointerId: 7 });

    const [hexBand] = screen.getAllByTestId('hex-selection-band');
    const [asciiBand] = screen.getAllByTestId('ascii-selection-band');
    expect(hexBand.style.left).toBe('18ch');
    expect(hexBand.style.width).toBe('12ch');
    expect(asciiBand.style.left).toBe('6ch');
    expect(asciiBand.style.width).toBe('5ch');
  });

  it('draws search hits and the active match above the selection layer', () => {
    render(
      <HexViewer
        rawBytes={Uint8Array.from({ length: 16 }, (_, index) => index)}
        baseOffset={0n}
        searchRanges={[
          { start: 1n, end: 5n },
          { start: 8n, end: 9n },
        ]}
        activeMatchStart={8n}
      />,
    );

    expect(screen.getAllByTestId('hex-search-band')).toHaveLength(2);
    expect(screen.getAllByTestId('ascii-search-band')).toHaveLength(2);
    expect(screen.getAllByTestId('hex-active-match-band')).toHaveLength(1);
    expect(screen.getByTestId('hex-active-match-band').style.left).toBe('25ch');
    expect(screen.getByTestId('hex-active-match-band').style.width).toBe('2ch');
    expect(screen.getByTestId('hex-byte-8').className).toContain('--forensics-hex-match-active-text');
    expect(screen.getByTestId('hex-byte-1').className).not.toContain('--forensics-hex-match-active-text');
  });
});
