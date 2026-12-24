myip(){

	# void-iso: Void/eudev names Wi-Fi interfaces wlpXsY (was: grep wlan0)
	ip addr | grep -E 'inet .* (wlan[0-9]+|wl[a-z0-9]+)$'

}
