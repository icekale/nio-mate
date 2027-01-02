import { t } from "../../apps/web/i18n.js";
import { Component, type ReactNode } from "react";

/** 画页面时出错，写明原因并可以重试，不留下一片空白 */
export class ErrorBoundary extends Component<{ children: ReactNode }, { problem?: Error }> {
  state: { problem?: Error } = {};
  static getDerivedStateFromError = (problem: Error) => ({ problem });
  render() {
    const { problem } = this.state;
    if (!problem) return this.props.children;
    return <div className="app loading">
      <p>{t`界面渲染出错：${problem.message}`}</p>
      <button type="button" className="btn primary" onClick={() => this.setState({ problem: undefined })}>{t`重试`}</button>
    </div>;
  }
}
