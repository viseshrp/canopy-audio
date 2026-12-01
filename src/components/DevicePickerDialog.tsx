import { useEffect, useMemo, useRef } from 'react';
import { Bluetooth, CheckCircle2, Headphones, RefreshCw, Unplug, X } from 'lucide-react';
import type { DeviceSnapshot, PairedHeadphoneCandidate } from '../shared/types';

interface DevicePickerDialogProps {
  open: boolean;
  snapshot: DeviceSnapshot;
  candidates: PairedHeadphoneCandidate[];
  busy: boolean;
  onClose: () => void;
  onScan: () => void;
  onConnect: (macAddress: string) => void;
  onDisconnect: () => void;
}

function normMac(mac: string | null | undefined): string {
  return (mac ?? '').replace(/[:\-]/g, '').toLowerCase();
}

export function DevicePickerDialog({
  open,
  snapshot,
  candidates,
  busy,
  onClose,
  onScan,
  onConnect,
  onDisconnect,
}: DevicePickerDialogProps) {
  const dialogRef = useRef<HTMLDialogElement>(null);
  const doneBtnRef = useRef<HTMLButtonElement>(null);
  const isReady = snapshot.connectionState === 'ready';
  const activeMac = isReady ? normMac(snapshot.identity?.macAddress) : '';

  useEffect(() => {
    const el = dialogRef.current;
    if (!el) return;
    if (open && !el.open) {
      el.returnValue = '';
      el.showModal();
      doneBtnRef.current?.focus({ preventScroll: true });
    } else if (!open && el.open) {
      el.close();
    }
  }, [open]);

  const handleClose = () => {
    const el = dialogRef.current;
    if (el) {
      el.returnValue = '';
    }
    onClose();
  };

  const handleBackdropClick = (e: React.MouseEvent<HTMLDialogElement>) => {
    if (e.target === dialogRef.current) {
      dialogRef.current?.close();
    }
  };

  // Ensure the active connected headset always appears first (even while scan refreshes)
  const orderedCandidates = useMemo(() => {
    const list = [...candidates];
    if (isReady && snapshot.identity?.macAddress) {
      const hasActive = list.some(
        (c) => normMac(c.macAddress) === normMac(snapshot.identity!.macAddress),
      );
      if (!hasActive) {
        list.unshift({
          macAddress: snapshot.identity.macAddress,
          name: snapshot.identity.modelName || snapshot.identity.macAddress,
          connected: true,
          hasMdrService: true,
          rfcommChannel: 9,
        });
      }
    }

    return list.sort((a, b) => {
      const aActive = activeMac !== '' && normMac(a.macAddress) === activeMac ? 1 : 0;
      const bActive = activeMac !== '' && normMac(b.macAddress) === activeMac ? 1 : 0;
      if (aActive !== bActive) return bActive - aActive;
      if (a.hasMdrService !== b.hasMdrService) return a.hasMdrService ? -1 : 1;
      if (a.connected !== b.connected) return a.connected ? -1 : 1;
      return (a.name || a.macAddress).localeCompare(b.name || b.macAddress);
    });
  }, [candidates, isReady, snapshot.identity, activeMac]);

  return (
    <dialog
      ref={dialogRef}
      className="studio-dialog device-picker-dialog"
      aria-labelledby="device-picker-title"
      onClose={handleClose}
      onClick={handleBackdropClick}
    >
      <div className="device-modal-header">
        <div className="dialog-title-row">
          <div className="dialog-icon info" aria-hidden="true">
            <Bluetooth size={19} />
          </div>
          <div>
            <h2 id="device-picker-title" className="card-title">
              Bluetooth Headphones
            </h2>
            <p className="card-subtitle" style={{ fontSize: '0.8rem' }}>
              {isReady && snapshot.identity?.modelName
                ? `Active link: ${snapshot.identity.modelName}`
                : 'Select a paired device to open control link'}
            </p>
          </div>
        </div>

        <div style={{ display: 'flex', alignItems: 'center', gap: 6 }}>
          <button
            type="button"
            className="btn btn-ghost"
            disabled={busy}
            onClick={onScan}
            aria-label="Scan paired Bluetooth devices"
          >
            <RefreshCw size={14} className={busy ? 'spin-icon' : undefined} aria-hidden="true" />
            <span>{busy ? 'Scanning…' : 'Scan'}</span>
          </button>
          <button
            type="button"
            className="btn btn-ghost btn-icon"
            onClick={() => dialogRef.current?.close()}
            aria-label="Close Bluetooth devices dialog"
          >
            <X size={16} aria-hidden="true" />
          </button>
        </div>
      </div>

      <div className="device-modal-list studio-scroll">
        {orderedCandidates.length === 0 ? (
          <div className="device-empty-state">
            <Headphones size={26} color="var(--ink-muted)" aria-hidden="true" />
            <p className="card-subtitle">
              {busy
                ? 'Scanning paired Bluetooth devices…'
                : 'No paired Bluetooth devices found. Pair your headphones in OS Bluetooth settings, then click Scan.'}
            </p>
          </div>
        ) : (
          orderedCandidates.map((cand) => {
            const isCurrent = activeMac !== '' && normMac(cand.macAddress) === activeMac;
            const displayName =
              isCurrent && snapshot.identity?.modelName
                ? snapshot.identity.modelName
                : cand.name || cand.macAddress;

            return (
              <div
                key={cand.macAddress}
                className={`candidate-row ${isCurrent ? 'is-active' : ''}`}
              >
                <div className="candidate-meta">
                  <div className="candidate-title-row">
                    {isCurrent ? (
                      <CheckCircle2 size={16} color="var(--teal)" aria-hidden="true" />
                    ) : (
                      <Headphones size={15} color="var(--ink-secondary)" aria-hidden="true" />
                    )}
                    <strong className="candidate-name">{displayName}</strong>
                    {isCurrent ? (
                      <span className="pill teal">Connected</span>
                    ) : cand.hasMdrService ? (
                      <span className="pill accent">Control Ready</span>
                    ) : cand.connected ? (
                      <span className="pill">OS Audio Active</span>
                    ) : null}
                  </div>
                  <p className="mono candidate-sub">
                    {isCurrent && snapshot.identity?.firmwareVersion
                      ? `FW ${snapshot.identity.firmwareVersion} · `
                      : ''}
                    {cand.macAddress}
                    {cand.rfcommChannel ? ` · Ch ${cand.rfcommChannel}` : ''}
                  </p>
                </div>

                {isCurrent ? (
                  <button
                    type="button"
                    className="btn btn-danger"
                    disabled={busy}
                    onClick={onDisconnect}
                  >
                    <Unplug size={14} aria-hidden="true" />
                    Disconnect
                  </button>
                ) : (
                  <button
                    type="button"
                    className={cand.hasMdrService ? 'btn btn-primary' : 'btn'}
                    disabled={busy}
                    onClick={() => onConnect(cand.macAddress)}
                  >
                    {isReady ? 'Switch' : 'Connect'}
                  </button>
                )}
              </div>
            );
          })
        )}
      </div>

      <div className="dialog-actions" style={{ justifyContent: 'space-between', alignItems: 'center' }}>
        <span style={{ fontSize: '0.78rem', color: 'var(--ink-muted)' }}>
          Pair new headsets in OS Bluetooth Settings
        </span>
        <button
          ref={doneBtnRef}
          type="button"
          className="btn"
          autoFocus
          onClick={() => dialogRef.current?.close()}
        >
          Done
        </button>
      </div>
    </dialog>
  );
}
