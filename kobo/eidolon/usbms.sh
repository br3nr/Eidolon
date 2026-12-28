#!/bin/sh
# Safe USB Mass Storage (USBMS) session helper for Eidolon on Kobo Sage (b300-ntx).
# Runs strictly from /tmp with zero open file handles on /mnt/onboard.
# Modeled after NiLuJe's KoboUSBMS & Plato's proven Kobo USBMS flow.

LOG="/tmp/eidolon-usbms.log"
echo "[usbms] starting USB Mass Storage session at $(date)" > "${LOG}"

# Avoid double-entering USBMS
if grep -q -e "^g_file_storage " -e "^g_mass_storage " /proc/modules 2>/dev/null; then
    echo "[usbms] already in USBMS session, skipping" >> "${LOG}"
    exit 0
fi

# Read Nickel version tag before unmounting /mnt/onboard
VERSION_TAG="/mnt/onboard/.kobo/version"
if [ -f "${VERSION_TAG}" ]; then
    SERIAL_NUMBER="$(cut -f1 -d',' "${VERSION_TAG}")"
    FW_VERSION="$(cut -f3 -d',' "${VERSION_TAG}")"
else
    SERIAL_NUMBER="N778000000000"
    FW_VERSION="4.38.23852"
fi

USB_VENDOR_ID="0x2237"
# Kobo Sage (cadmus) USB Product ID
USB_PRODUCT_ID="0x4231"
PARTITION="/dev/mmcblk0p3"
PARTITIONS="${PARTITION}"
[ -e "/dev/mmcblk1p1" ] && PARTITIONS="${PARTITIONS},/dev/mmcblk1p1"

# Flush caches and safely unmount /mnt/onboard (and /mnt/sd if present)
cd /tmp || exit 1
sync
echo 3 > /proc/sys/vm/drop_caches 2>/dev/null || true

for mp in /mnt/sd /mnt/onboard; do
    if grep -q " ${mp} " /proc/mounts 2>/dev/null; then
        if ! umount "${mp}" >> "${LOG}" 2>&1; then
            sleep 1
            sync
            if ! umount "${mp}" >> "${LOG}" 2>&1; then
                echo "[usbms] ERROR: failed to unmount ${mp}; aborting safely" >> "${LOG}"
                exit 1
            fi
        fi
    fi
done

PLATFORM_DIR="/drivers/${PLATFORM:-b300-ntx}"
GADGETS_DIR="${PLATFORM_DIR}/usb/gadget"
MODULE_USED=""

if [ -e "${PLATFORM_DIR}/g_mass_storage.ko" ]; then
    insmod "${PLATFORM_DIR}/g_mass_storage.ko" \
        file="${PARTITIONS}" stall=0 removable=1 \
        idVendor="${USB_VENDOR_ID}" idProduct="${USB_PRODUCT_ID}" \
        iManufacturer="Kobo" iProduct="eReader-${FW_VERSION}" \
        iSerialNumber="${SERIAL_NUMBER}" >> "${LOG}" 2>&1 && MODULE_USED="g_mass_storage"
elif [ -e "${GADGETS_DIR}/g_mass_storage.ko" ]; then
    insmod "${GADGETS_DIR}/g_mass_storage.ko" \
        file="${PARTITIONS}" stall=0 removable=1 \
        idVendor="${USB_VENDOR_ID}" idProduct="${USB_PRODUCT_ID}" \
        iManufacturer="Kobo" iProduct="eReader-${FW_VERSION}" \
        iSerialNumber="${SERIAL_NUMBER}" >> "${LOG}" 2>&1 && MODULE_USED="g_mass_storage"
elif [ -e "${GADGETS_DIR}/g_file_storage.ko" ]; then
    insmod "${GADGETS_DIR}/g_file_storage.ko" \
        file="${PARTITIONS}" stall=0 removable=1 \
        vendor="${USB_VENDOR_ID}" product="${USB_PRODUCT_ID}" \
        vendor_id="Kobo" product_id="eReader-${FW_VERSION}" \
        SN="${SERIAL_NUMBER}" >> "${LOG}" 2>&1 && MODULE_USED="g_file_storage"
fi

if [ -z "${MODULE_USED}" ]; then
    echo "[usbms] ERROR: could not load USB mass storage gadget module in ${PLATFORM_DIR}" >> "${LOG}"
else
    echo "[usbms] loaded ${MODULE_USED} for ${PARTITIONS}" >> "${LOG}"
    # Give host OS a moment to enumerate the volume
    sleep 3

    LUN_FILE="$(find /sys/devices -name file -path '*lun0/file' 2>/dev/null | head -n 1)"
    echo "[usbms] watching usb/online and lun0=${LUN_FILE:-none}" >> "${LOG}"

    # Wait until either the USB cable is unplugged OR the host ejects the volume
    while true; do
        # Check Kobo Sage BD71828 USB online sysfs
        if [ -r /sys/class/power_supply/usb/online ]; then
            ONLINE="$(cat /sys/class/power_supply/usb/online 2>/dev/null | tr -d '\n\r ')"
            if [ "${ONLINE}" = "0" ]; then
                echo "[usbms] USB cable unplugged (usb/online=0)" >> "${LOG}"
                break
            fi
        elif [ -r /sys/class/power_supply/battery/status ]; then
            BSTAT="$(cat /sys/class/power_supply/battery/status 2>/dev/null | tr -d '\n\r')"
            if [ "${BSTAT}" = "Discharging" ]; then
                echo "[usbms] USB cable unplugged (battery=Discharging)" >> "${LOG}"
                break
            fi
        fi

        # Check if host OS ejected the removable mass storage medium
        if [ -n "${LUN_FILE}" ] && [ -r "${LUN_FILE}" ]; then
            BACKING="$(cat "${LUN_FILE}" 2>/dev/null | tr -d '\n\r ')"
            if [ -z "${BACKING}" ]; then
                echo "[usbms] host ejected volume (lun0/file empty)" >> "${LOG}"
                break
            fi
        fi

        usleep 200000 2>/dev/null || sleep 1
    done

    sync
    rmmod "${MODULE_USED}" >> "${LOG}" 2>&1 || true
    usleep 150000 2>/dev/null || true
fi

# Remount /mnt/onboard immediately when clean (~1s return on clean eject).
# If mount fails OR the kernel flags an unclean/dirty FAT32 unmount (e.g. cable
# yanked mid-write without ejecting), run dosfsck -a -w and remount cleanly.
MOUNT_ARGS="noatime,nodiratime,shortname=mixed,utf8"
mount_onboard() {
    mount -t vfat -o "${MOUNT_ARGS},tz=UTC" "${PARTITION}" /mnt/onboard >> "${LOG}" 2>&1 || \
        mount -t vfat -o "${MOUNT_ARGS}" "${PARTITION}" /mnt/onboard >> "${LOG}" 2>&1
}

if ! mount_onboard; then
    echo "[usbms] initial remount failed; running dosfsck repair..." >> "${LOG}"
    dosfsck -a -w "${PARTITION}" >> "${LOG}" 2>&1 || true
    mount_onboard
elif dmesg 2>/dev/null | tail -n 12 | grep -qi "not properly unmounted"; then
    echo "[usbms] kernel reported dirty FAT volume; repairing with dosfsck..." >> "${LOG}"
    umount /mnt/onboard >> "${LOG}" 2>&1 || true
    dosfsck -a -w "${PARTITION}" >> "${LOG}" 2>&1 || true
    mount_onboard
fi

if [ -e "/dev/mmcblk1p1" ] && [ -d "/mnt/sd" ]; then
    mount -t vfat -o "${MOUNT_ARGS},tz=UTC" /dev/mmcblk1p1 /mnt/sd >> "${LOG}" 2>&1 || \
        mount -t vfat -o "${MOUNT_ARGS}" /dev/mmcblk1p1 /mnt/sd >> "${LOG}" 2>&1 || true
fi

echo "[usbms] remounted /mnt/onboard cleanly at $(date)" >> "${LOG}"
exit 0
