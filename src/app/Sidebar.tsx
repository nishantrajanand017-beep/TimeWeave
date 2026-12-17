import { Icon } from "../components/Icon";
import { CaptureControls } from "./CaptureControls";
import { PRIMARY_VIEWS, SECONDARY_VIEWS, type ViewDefinition, type ViewId } from "./views";

interface SidebarProps {
  active: ViewId;
  onNavigate: (view: ViewId) => void;
}

function NavList({
  views,
  active,
  onNavigate,
}: SidebarProps & { views: readonly ViewDefinition[] }) {
  return (
    <ul className="nav-list">
      {views.map((v) => (
        <li key={v.id}>
          <button
            type="button"
            className="nav-item"
            aria-current={v.id === active ? "page" : undefined}
            onClick={() => {
              onNavigate(v.id);
            }}
          >
            <Icon name={v.icon} />
            <span>{v.label}</span>
          </button>
        </li>
      ))}
    </ul>
  );
}

export function Sidebar({ active, onNavigate }: SidebarProps) {
  return (
    <nav className="sidebar" aria-label="Primary">
      <div className="sidebar-brand">
        <Icon name="clock" />
        <span>Digital Time Machine</span>
      </div>
      <NavList views={PRIMARY_VIEWS} active={active} onNavigate={onNavigate} />
      <div className="sidebar-spacer" />
      <CaptureControls />
      <NavList views={SECONDARY_VIEWS} active={active} onNavigate={onNavigate} />
    </nav>
  );
}
