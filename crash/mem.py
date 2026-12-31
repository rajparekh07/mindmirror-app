import gdb, re
for l in gdb.execute('maint info sections', to_string=True).splitlines():
    m = re.search(r'0x([0-9a-f]+)->0x([0-9a-f]+)', l)
    if m and int(m[1], 16) % 0x4000000 == 0 and int(m[1], 16) > 0x7f0000000000:
        print('HEAP', m[0]); gdb.execute('x/1100gx 0x%s' % m[1])
