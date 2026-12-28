import { useId, type ReactNode } from 'react';

type FieldAttributes = {
  id: string;
  'aria-describedby'?: string;
};

export function SettingsFieldRow({
  label,
  children,
  description,
}: {
  label: string;
  children: ReactNode | ((field: FieldAttributes) => ReactNode);
  description?: string;
}) {
  const id = useId();
  const descriptionId = description ? `${id}-description` : undefined;
  const isField = typeof children === 'function';

  return (
    <div className="grid grid-cols-[180px_1fr] items-start gap-6 border-b border-app-border py-4 last:border-b-0 max-[720px]:grid-cols-1 max-[720px]:gap-2">
      <div>
        {isField ? (
          <label htmlFor={id} className="app-text-control text-app-ink">{label}</label>
        ) : (
          <span id={id} className="app-text-control text-app-ink">{label}</span>
        )}
        {description ? (
          <p id={descriptionId} className="app-text-caption mt-0.5 text-app-ink-muted">{description}</p>
        ) : null}
      </div>
      {isField ? (
        <div className="max-w-md">{children({ id, 'aria-describedby': descriptionId })}</div>
      ) : (
        <div className="max-w-md" role="group" aria-labelledby={id} aria-describedby={descriptionId}>
          {children}
        </div>
      )}
    </div>
  );
}
