import { TextViewerController } from './text-viewer/TextViewerController';
import type { TextViewerProps } from './text-viewer/types';

export type { TextViewerProps };

/** Stable viewer entry; search state and viewport orchestration live in the controller. */
export function TextViewer(props: TextViewerProps) {
  return <TextViewerController {...props} />;
}
