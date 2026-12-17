import { useEffect, useState } from "react";
import { call, toCommandError } from "../lib/ipc";

/**
 * Shows a stored screenshot. The PNG bytes come from the backend over IPC
 * (no file system access from the page) and are shown via a blob URL.
 */
export function ScreenshotImage({
  id,
  alt,
  className,
}: {
  id: number;
  alt: string;
  className?: string;
}) {
  // Keyed by id so a new id shows "loading" without resetting state in the effect.
  const [loaded, setLoaded] = useState<{ id: number; src?: string; error?: string } | null>(null);

  useEffect(() => {
    let active = true;
    let url: string | null = null;
    call("get_screenshot_image", { id }).then(
      (bytes) => {
        if (!active) return;
        url = URL.createObjectURL(new Blob([bytes], { type: "image/png" }));
        setLoaded({ id, src: url });
      },
      (e: unknown) => {
        if (active) setLoaded({ id, error: toCommandError(e).message });
      },
    );
    return () => {
      active = false;
      if (url) URL.revokeObjectURL(url);
    };
  }, [id]);

  const current = loaded?.id === id ? loaded : null;
  const error = current?.error;
  const src = current?.src;
  if (error) {
    return (
      <p className={`inline-notice ${className ?? ""}`} role="alert">
        {error}
      </p>
    );
  }
  if (!src) return <div className={`screenshot-placeholder ${className ?? ""}`} aria-busy="true" />;
  return <img className={className} src={src} alt={alt} />;
}
