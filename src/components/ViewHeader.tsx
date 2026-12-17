import type { ReactNode } from "react";

interface ViewHeaderProps {
  title: string;
  description?: string;
  actions?: ReactNode;
}

export function ViewHeader({ title, description, actions }: ViewHeaderProps) {
  return (
    <header className="view-header">
      <div>
        <h1 className="view-title">{title}</h1>
        {description && <p className="view-description">{description}</p>}
      </div>
      {actions && <div className="view-actions">{actions}</div>}
    </header>
  );
}
