import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";

import type {
  DeviceListResponse,
  FilesystemDetectInput,
  ImagingStartInput,
  OpenImageInput,
  RecoveryExportInput,
  RecoveryPreviewInput,
  ScanStartInput
} from "@shared/contracts";
import { ensureOperation } from "@/stores/operation-store";
import { recoverxApi } from "./recoverx";

export const queryKeys = {
  appInfo: ["app-info"] as const,
  engineStatus: ["engine-status"] as const,
  devices: ["devices"] as const
};

export function useAppInfo() {
  return useQuery({
    queryKey: queryKeys.appInfo,
    queryFn: recoverxApi.getAppInfo,
    retry: false
  });
}

export function useEngineStatus() {
  return useQuery({
    queryKey: queryKeys.engineStatus,
    queryFn: recoverxApi.getEngineStatus,
    retry: false
  });
}

export function useDevices() {
  return useQuery({
    queryKey: queryKeys.devices,
    queryFn: recoverxApi.listDevices,
    retry: false,
    staleTime: 10_000
  });
}

export function useRestartEngine() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: recoverxApi.restartEngine,
    onSuccess: (status) => {
      queryClient.setQueryData(queryKeys.engineStatus, status);
      void queryClient.invalidateQueries({ queryKey: queryKeys.devices });
      void queryClient.invalidateQueries({ queryKey: queryKeys.appInfo });
    }
  });
}

export function useRefreshDevices() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: recoverxApi.listDevices,
    onSuccess: (data) => {
      queryClient.setQueryData(queryKeys.devices, data);
      void queryClient.invalidateQueries({ queryKey: queryKeys.engineStatus });
    }
  });
}

export function useOpenImage() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (input: OpenImageInput) => recoverxApi.openImage(input),
    onSuccess: (device) => {
      queryClient.setQueryData<DeviceListResponse>(queryKeys.devices, (current) => {
        if (!current) return current;
        return {
          ...current,
          devices: [...current.devices.filter((entry) => entry.id !== device.id), device]
        };
      });
    }
  });
}

export function useScanPartitions() {
  return useMutation({
    mutationFn: (deviceId: string) => recoverxApi.scanPartitions(deviceId)
  });
}

export function useDetectFilesystem() {
  return useMutation({
    mutationFn: (input: FilesystemDetectInput) => recoverxApi.detectFilesystem(input)
  });
}

export function useStartScan() {
  return useMutation({
    mutationFn: (input: ScanStartInput) => recoverxApi.startScan(input),
    onSuccess: (started) => ensureOperation(started.operationId)
  });
}

export function useCancelOperation() {
  return useMutation({
    mutationFn: (operationId: string) => recoverxApi.cancelOperation(operationId)
  });
}

export function usePreviewFile() {
  return useMutation({
    mutationFn: (input: RecoveryPreviewInput) => recoverxApi.previewFile(input)
  });
}

export function useExportFiles() {
  return useMutation({
    mutationFn: (input: RecoveryExportInput) => recoverxApi.exportFiles(input),
    onSuccess: (started) => ensureOperation(started.operationId)
  });
}

export function useStartImaging() {
  return useMutation({
    mutationFn: (input: ImagingStartInput) => recoverxApi.startImaging(input),
    onSuccess: (started) => ensureOperation(started.operationId)
  });
}

export function useSmartQuery() {
  return useMutation({
    mutationFn: (deviceId: string) => recoverxApi.querySmart(deviceId)
  });
}

export function usePickDirectory() {
  return useMutation({
    mutationFn: (title?: string) => recoverxApi.pickDirectory(title ? { title } : undefined)
  });
}

export function usePickFile() {
  return useMutation({
    mutationFn: (title?: string) => recoverxApi.pickFile(title ? { title } : undefined)
  });
}

export function useSaveFile() {
  return useMutation({
    mutationFn: (input?: { title?: string; defaultPath?: string }) =>
      recoverxApi.saveFile(input)
  });
}
