myip(){

	# Void/eudev names Wi-Fi interfaces wlpXsY
	ip addr | grep -E 'inet .* (wlan[0-9]+|wl[a-z0-9]+)$'

}
