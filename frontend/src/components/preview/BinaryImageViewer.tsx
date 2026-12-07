import { useEffect, useState } from 'react';
import { ImageViewer } from '@/components/viewers/ImageViewer';
import type { ImagePreviewResponse } from '@/types/models';

export function BinaryImageViewer({ image, fileName }: { image: ImagePreviewResponse; fileName?: string }) {
  const [url, setUrl] = useState<string>();
  useEffect(() => {
    const value = URL.createObjectURL(new Blob([new Uint8Array(image.data)], { type: image.mimeType }));
    setUrl(value);
    return () => URL.revokeObjectURL(value);
  }, [image]);
  return url ? <ImageViewer src={url} mimeType={image.mimeType} fileName={fileName} /> : null;
}
