export DEBIAN_FRONTEND=noninteractive LANG=C.UTF-8
apt-get update -q >/dev/null; apt-get install -y -q --no-install-recommends xvfb openbox gdb gcc libc6-dev libvulkan-dev >/dev/null 2>&1
apt-get install -y -q /files/mindmirror-linux-x86_64.deb >/dev/null 2>&1
useradd -m me; ulimit -c unlimited; gcc -O1 -o /vkt /crash/vk.c -lvulkan -lpthread
case $1 in
  layers-off) set -- VK_LOADER_LAYERS_DISABLE='~implicit~' ;;
  software-only) set -- VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.json ;;
  drivers-only) set -- VKT=1 ;;
  *) set -- A=1 ;;
esac
worker() {
  w=$1; shift
  Xvfb :$w -screen 0 1280x860x24 >/dev/null 2>&1 &
  sleep 2; runuser -u me -- env DISPLAY=:$w openbox >/dev/null 2>&1 &
  sleep 1; n=0 died=0
  while [ $SECONDS -lt 780 ]; do
    if [ "$1" = VKT=1 ]; then DISPLAY=:$w /vkt 1 >/tmp/log$w 2>&1; code=$?; [ $code = 0 ] && code=124
    else rm -rf /tmp/home$w; mkdir /tmp/home$w; chown me /tmp/home$w
      runuser -u me -- env DISPLAY=:$w HOME=/tmp/home$w "$@" timeout -k 2 1.6 mindmirror >/tmp/log$w 2>&1; code=$?; fi
    n=$((n+1)); [ $code = 124 ] || { died=$((died+1)); echo "DIED start $n exit $code after:"; tail -3 /tmp/log$w | cut -c1-200; }
  done
  echo "RESULT: $died of $n died"
}
SECONDS=0; for w in 11 12 13 14 15 16 17 18; do worker $w "$@" & done
sleep 800
for core in $(ls /tmp/core.* 2>/dev/null | head -4); do
  exe=/usr/bin/mindmirror; case $core in *vkt*) exe=/vkt ;; esac
  echo "TRACE $core"
  gdb -batch -ex bt -ex "info registers" -ex "info threads" -ex "thread apply all bt 14" -ex "info sharedlibrary" -ex "source /crash/mem.py" $exe "$core" 2>&1 | grep -vE "^\[New LWP|^warning" | cut -c1-200 | head -1500
done
