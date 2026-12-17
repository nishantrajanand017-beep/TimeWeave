&#x20;\<div align="center">

# ⏳ TimeWeave

### Your Digital Life. Remembered.

**A local-first desktop activity memory system that helps you understand, revisit, and explore your digital journey.**

\<br/>

\<!-- Replace with your actual logo -->

\<img src="assets/timeweave-logo.png" alt="TimeWeave Logo" width="180"/>

\<br/>



\


\<br/>

**Created by [Nishant Raj Anand](https://github.com/nishantrajanand017-beep)**

\</div>

---

## 🎬 See TimeWeave in Action

\<div align="center">

### Application Demo

\<!-- Replace this GIF with your actual application demo -->

\<img src="assets/demo.gif" alt="TimeWeave Application Demo" width="90%"/>

\<br/>

*An overview of the TimeWeave desktop experience.*

### Watch the Full Video

\<!-- Replace the URL with your YouTube video or hosted MP4 -->

\<a href="YOUR_VIDEO_LINK">
&#x20; \<img src="assets/video-thumbnail.png" alt="Watch TimeWeave Demo Video" width="75%"/>
\</a>

\<p>\<i>Click the thumbnail to watch the complete demonstration.\</i>\</p>

\</div>

---

## 🌌 What is TimeWeave?

TimeWeave is a local-first desktop application designed to help you remember and understand your digital activities.

Throughout the day, we interact with applications, browse websites, work on projects, open files, and switch between different tasks. Most of these activities disappear into the background and become difficult to recall later.

**TimeWeave brings these activities together into one searchable digital memory.**

It captures permitted activity metadata, organizes it into timelines and sessions, and provides ways to explore your digital history through visual analytics and a knowledge graph.

The goal is simple:

> Never lose track of what you worked on, where you worked on it, or how your digital day unfolded.

## ✨ Key Features

### 1. Activity Tracking

- Track foreground applications and window activity.
- Record application usage history.
- Organize activities into sessions.
- Maintain chronological activity records.
- Provide explicit start, pause, resume, and stop controls.

### 2. Browser Activity

- Optional browser integration through a Chrome extension.
- Record permitted browsing activity.
- Store sanitized URLs, domains, and page titles.
- Organize browser visits into your activity history.
- Browser integration remains separately controlled by the user.

### 3. File and Folder Activity

- Monitor explicitly approved folders.
- Store permitted file and folder metadata.
- Track supported file-system activity.
- Manage folder exclusions and monitoring permissions.
- Never automatically read file contents.

### 4. Interactive Timeline

Explore your digital history through different time perspectives.

- Daily activity timeline.
- Weekly activity overview.
- Monthly activity overview.
- Session-based grouping.
- Activity details and filtering.
- Date-range navigation.

### 5. Visual Analytics Dashboard

Understand your digital activity through visual representations.

- Application-wise usage.
- Project-wise activity.
- Browser activity breakdown.
- Daily and weekly usage trends.
- Activity heatmaps.
- Session duration distributions.
- Historical comparisons.

### 6. Knowledge Graph

Explore connections between different parts of your digital activity.

The Knowledge Graph is designed to represent relationships between:

- Applications
- Browser pages and domains
- Files and folders
- Projects
- Sessions
- Activity events

Explore connections using an interactive graph with zooming, panning, node selection, search, and filtering.

### 7. Local AI and Digital Memory

The planned AI layer is designed to make your activity history easier to understand.

It aims to support:

- Natural-language activity searches.
- Questions about previous work.
- Daily and weekly summaries.
- Project-based activity summaries.
- Contextual retrieval from stored activity data.

AI processing is intended to use local inference rather than external AI APIs.

---

## 🖥️ Application Preview

\<div align="center">

### Dashboard

\<img src="assets/dashboard.gif" alt="TimeWeave Dashboard" width="90%"/>

### Activity Timeline

\<img src="assets/timeline.gif" alt="Activity Timeline" width="90%"/>

### Visual Analytics

\<img src="assets/analytics.gif" alt="Visual Analytics Dashboard" width="90%"/>

### Knowledge Graph

\<img src="assets/knowledge-graph.gif" alt="Interactive Knowledge Graph" width="90%"/>

\</div>

*Replace these preview files with actual application recordings.*

---

## 🧠 Why TimeWeave?

| Traditional Activity History                   | TimeWeave                 |
| ---------------------------------------------- | ------------------------- |
| Scattered activity records                     | Unified activity history  |
| Difficult to revisit past work                 | Searchable digital memory |
| Limited visual exploration                     | Timeline and analytics    |
| Isolated activity information                  | Connected knowledge graph |
| Depends on external services in many workflows | Local-first architecture  |

---

## 🏗️ System Architecture

TimeWeave uses a modular architecture built around a Rust backend, React frontend, and local SQLite database.

```text
                 TIMEWEAVE
                     |
          +----------+----------+
          |                     |
     React Frontend         Tauri Desktop
          |                     |
          +----------+----------+
                     |
                Rust Backend
                     |
       +-------------+-------------+
       |             |             |
  Activity       Browser       File System
  Capture        Integration   Metadata
       |             |             |
       +-------------+-------------+
                     |
                SQLite Database
                     |
          +----------+----------+
          |                     |
     Timeline & Search     Analytics
          |                     |
          +----------+----------+
                     |
              Local AI Layer
                     |
              Digital Memory
```

### Technology Stack

| Technology         | Purpose                              |
| ------------------ | ------------------------------------ |
| Rust               | Core backend and activity processing |
| Tauri 2            | Native desktop application           |
| React              | Frontend interface                   |
| TypeScript         | Type-safe frontend development       |
| Vite               | Frontend build tooling               |
| SQLite             | Local activity storage               |
| SQLite FTS5        | Full-text search                     |
| Ollama             | Local AI inference                   |
| Chrome Manifest V3 | Browser integration                  |
| Vitest             | Frontend testing                     |
| Cargo              | Rust workspace and builds            |

---

## 🔐 Privacy Comes First

TimeWeave is designed around user control and local data ownership.

- Activity capture does not start automatically.
- The user controls when tracking starts and stops.
- Browser integration requires separate opt-in.
- Folder monitoring requires explicit approval.
- Activity data is stored locally.
- No cloud synchronization is built into the core workflow.
- No automatic screenshots.
- No keylogging or clipboard monitoring.
- No microphone, webcam, or audio recording.
- No automatic reading of file contents.
- No browser passwords, form contents, or incognito monitoring.

**Your digital activity should remain under your control.**

---

## 🚀 Getting Started

### Prerequisites

Install the development tools required by the project:

- Node.js and npm
- Rust stable toolchain
- Windows development dependencies for Tauri
- Git

### Clone the Repository

```bash
git clone https://github.com/nishantrajanand017-beep/TimeWeave.git
```

### Navigate to the Project

```bash
cd TimeWeave
```

### Install Dependencies

```bash
npm install
```

### Run the Desktop Application

```bash
npx tauri dev
```

The development application should launch after the frontend and Rust backend compile successfully.

---

## 📁 Project Structure

```text
TimeWeave/
│
├── contracts/
│
├── crates/
│   ├── dtm-core/
│   ├── dtm-browser/
│   └── ...
│
├── extension/
│   └── Chrome Extension
│
├── src/
│   ├── components/
│   ├── pages/
│   ├── services/
│   └── ...
│
├── src-tauri/
│   ├── src/
│   ├── capabilities/
│   └── tauri.conf.json
│
├── Cargo.toml
├── package.json
├── ARCHITECTURE.md
├── DATABASE.md
├── DEVELOPMENT.md
├── PRIVACY.md
├── ROADMAP.md
└── README.md
```

*The directory structure above is a high-level overview; individual modules may evolve during development.*

---

## 🗺️ Roadmap

- [x] Phase 0 — Project foundation and desktop architecture
- [x] Phase 1 — Activity capture and local storage
- [x] Phase 2 — Timeline and activity visualization
- [x] Phase 3 — Local AI and digital memory
- [x] Phase 4 — Finalization, reliability, and release

Additional development areas include improved visual analytics, knowledge graph exploration, browser activity, and file activity visibility.

---

## 🧪 Testing and Reliability

The project uses automated tests and development checks to validate core functionality.

Testing areas include:

- Rust backend tests.
- Frontend component and logic tests.
- Database and migration tests.
- Browser integration tests.
- Privacy validation.
- Formatting and linting.
- Build and compilation checks.

---

## 🤝 Contributing

Contributions, suggestions, bug reports, and feature ideas are welcome.

1. Fork the repository.
2. Create a feature branch.
3. Make your changes.
4. Test your changes.
5. Submit a pull request.

Please respect the project's privacy-first principles when proposing new functionality.

---

## 📌 Future Vision

TimeWeave aims to become more than an activity tracker.

It is intended to become a personal digital memory system — a place where applications, projects, browsing history, files, sessions, and work patterns can be explored together.

Instead of asking:

**"What was I doing yesterday?"**

You should be able to explore your own digital history and find the answer.

---

\<div align="center">

## 👨‍💻 About the Developer

### Nishant Raj Anand

**Creator and Developer of TimeWeave**



[Explore the TimeWeave Repository](https://github.com/nishantrajanand017-beep/TimeWeave)

\<br/>

*Designed to remember your digital journey.*

### ⏳ TIMEWEAVE

**Your Digital Life. Remembered.**

\</div>
