#include <vulkan/vulkan.h>
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
/* one thread: load the drivers, list the cards, make a device on the first, put it all away, end */
static int mode; static volatile int over;
static void *warm(void *_) {
  const char *ie[] = {"VK_KHR_surface", "VK_KHR_xcb_surface", "VK_KHR_wayland_surface"};
  VkApplicationInfo ai = {VK_STRUCTURE_TYPE_APPLICATION_INFO, 0, "t", 1, "t", 1, VK_API_VERSION_1_3};
  VkInstanceCreateInfo ci = {VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO, 0, 0, &ai, 0, 0, 3, ie};
  VkInstance in; uint32_t n = 0;
  vkEnumerateInstanceExtensionProperties(0, &n, 0);
  VkExtensionProperties *ep = malloc(n * sizeof *ep); vkEnumerateInstanceExtensionProperties(0, &n, ep); free(ep);
  if (vkCreateInstance(&ci, 0, &in)) { puts("no instance"); exit(3); }
  VkPhysicalDevice pd[8]; n = 8; vkEnumeratePhysicalDevices(in, &n, pd);
  if (n && mode) {
    float q = 1; VkDeviceQueueCreateInfo qi = {VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO, 0, 0, 0, 1, &q};
    VkDeviceCreateInfo di = {VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO, 0, 0, 1, &qi}; VkDevice d;
    if (!vkCreateDevice(pd[0], &di, 0, &d)) vkDestroyDevice(d, 0);
  }
  vkDestroyInstance(in, 0);
  return 0;
}
int main(int c, char **v) {
  mode = c > 1 && atoi(v[1]); pthread_t t; pthread_create(&t, 0, warm, 0);
  for (int i = 0; i < 2000; i++) { free(malloc(24 + i % 900)); }
  pthread_join(t, 0); return 0;
}
